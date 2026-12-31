use super::*;
use aether_inference::{Request, RuntimeBackend, State};
use data::Sample;
use ir::policy::apply;
struct Block {
    backend: RuntimeBackend,
    c: Config,
    events: File,
    remaining: usize,
    tokens: usize,
}
impl Block {
    fn open(s: &mut Session<'_>, j: &Job, backend: &str) -> Result<Self> {
        s.check()?;
        let mut c = s.c.clone();
        let i = &mut c.inference;
        i.backend = backend.into();
        i.context_length = 2048;
        i.temperature = 0.;
        i.seed = 42;
        i.num_thread = Some(4);
        i.max_output_tokens = if j.name == "qa" { 48 } else { 8 };
        c.native.threads_batch = Some(if j.name == "backend" { 4 } else { 8 });
        c.native.batch_size = 256;
        c.native.micro_batch_size = 128;
        c.native.prefix_cache = false;
        c.native.exact_fit = false;
        c.native.reuse_scope = "synthetic-A".into();
        c.execution.stream = false;
        if backend == "ollama" {
            i.keep_alive_seconds = Some(30)
        }
        let mut b = RuntimeBackend::new(&c)?;
        let meta = b.discover_until(
            s.end.min(exec::deadline(&c, Instant::now())),
            s.cancel.clone(),
        )?;
        ensure!(
            meta.model.digest.as_deref() == Some(crate::historical_digest(&c)),
            "model identity mismatch"
        );
        s.meta[backend] = json!(meta);
        let events = File::create_new(s.dir.join(format!("{}-{backend}.jsonl", j.name)))?;
        let mut block = Self {
            backend: b,
            c,
            events,
            remaining: j.max_calls,
            tokens: j.max_tokens,
        };
        block.call(s, "warmup", "Return only OK.", None)?;
        Ok(block)
    }
    fn call(
        &mut self,
        s: &Session<'_>,
        key: &str,
        prompt: &str,
        system: Option<&str>,
    ) -> Result<exec::Generation> {
        s.check()?;
        let c = &mut self.c;
        let cap = c.inference.max_output_tokens as usize;
        ensure!(
            self.remaining > 0 && self.tokens >= cap,
            "suite generation bound"
        );
        self.remaining -= 1;
        self.tokens -= cap;
        let left = s.end.saturating_duration_since(Instant::now()).as_secs();
        ensure!(left > 0, "session deadline");
        c.runtime.request_timeout_seconds = c.runtime.request_timeout_seconds.min(left);
        if c.inference.backend == "native" {
            self.backend.configure(c)?
        }
        let req = Request::new(&c.inference, prompt, system);
        let r = crate::measure_controlled(
            c,
            &mut self.backend,
            &req,
            s.cancel.clone(),
            &mut |_| Ok(()),
            |_| Ok(()),
        )?;
        line(
            &mut self.events,
            &json!({"key":key,"limit":cap,"prompt":ir::hash(prompt),"record":r}),
        )?;
        ensure!(
            r.error.is_none()
                && r.resources.sampling_error.is_none()
                && matches!(r.execution.state, State::Completed | State::Truncated),
            "generation {key} failed: {:?} {:?}",
            r.execution.state,
            r.error
        );
        let response = r.response.context("missing response")?;
        let tokens = response.timings.eval_count;
        ensure!(
            tokens.is_some_and(|v| v <= cap as u64),
            "invalid token accounting"
        );
        Ok(exec::Generation {
            text: Some(response.text),
            tokens,
            attempted: true,
            state: r.execution.state,
            resources: r.resources,
            diagnostics: json!(response.timings),
        })
    }
}
pub fn measure(s: &mut Session<'_>, j: &Job) -> Result<()> {
    if j.name == "backend" {
        let mut c = s.c.clone();
        c.inference.backend = "ollama".into();
        let mut local = RuntimeBackend::new(&c)?;
        let meta = local.discover_until(
            s.end.min(Instant::now() + Duration::from_secs(10)),
            s.cancel.clone(),
        );
        s.check()?;
        match meta {
            Ok(m) if m.model.digest.as_deref() == Some(crate::historical_digest(&c)) => {}
            Ok(_) => {
                s.meta["skip"] = json!("incompatible local Ollama model");
                return Ok(());
            }
            Err(e) => {
                s.meta["skip"] = json!(format!("local Ollama unavailable: {e}"));
                return Ok(());
            }
        }
    }
    match j.name.as_str() {
        "selective" => selective(s, j),
        "qa" => qa(s, j),
        _ => native(s, j),
    }
}
fn native(s: &mut Session<'_>, j: &Job) -> Result<()> {
    let cache = j.name == "prefix";
    let cases = crate::native::cases(if cache {
        "native-cache"
    } else {
        "backend-comparison"
    });
    let mut seen = BTreeMap::<(usize, usize), String>::new();
    let mut rows = BTreeMap::<(usize, String), Vec<Value>>::new();
    let mut block = None;
    for rep in 0..j.repetitions {
        for k in 0..2 {
            let arm = &j.conditions[(rep + k) % 2];
            if !cache || block.is_none() {
                drop(block.take());
                block = Some(Block::open(s, j, if cache { "native" } else { arm })?);
            } else if let Some(b) = block.as_mut()
                && rep == 0
            {
                b.c.inference.max_output_tokens = 8;
                b.call(s, "warmup", "Return only OK.", None)?;
            }
            let b = block.as_mut().unwrap();
            b.c.native.prefix_cache = arm == "on";
            b.c.native.reuse_scope = "synthetic-A".into();
            for (i, (name, prompt, limit, expected)) in cases.iter().enumerate() {
                b.c.inference.max_output_tokens = *limit;
                if *name == "scope" {
                    b.c.native.reuse_scope = "synthetic-B".into()
                }
                let system = matches!(*name, "scope" | "system").then_some("Answer briefly.");
                let t = Instant::now();
                let g = b.call(s, &format!("{rep}-{arm}-{name}"), prompt, system)?;
                let ns = t.elapsed().as_nanos();
                let raw = g.text.unwrap_or_default();
                let hash = ir::hash(&raw);
                if let Some(other) = seen.insert((rep, i), hash.clone()) {
                    s.meta["parity"][format!("{rep}-{name}")] = json!(other == hash);
                }
                let d = &g.diagnostics;
                let n = &d["native"];
                if cache && (arm == "off" || matches!(*name, "scope" | "system")) {
                    ensure!(n["reused"] == 0, "unexpected reuse")
                }
                let row = json!({"quality":expected.map(|v|raw.trim()==v),"ns":ns,"prompt_tokens":d["prompt_eval_count"],"logical":n["logical_tokens"],"reused":n["reused"],"prompt_ns":d["prompt_eval_duration_ns"],"generation_ns":d["eval_duration_ns"],"first_ns":n["first_sample_ns"],"tokens":g.tokens,"peak":g.resources.sampled_peak_aether_working_set_bytes,"output_hash":hash,"calls":1,"failed":false});
                rows.entry((i, arm.clone())).or_default().push(row);
            }
        }
    }
    for ((i, arm), samples) in rows {
        let mut m = json!({});
        for k in samples[0].as_object().unwrap().keys() {
            m[k] = json!(evaluate::avg(
                samples.iter().filter_map(|x| stats::number(&x[k]))
            ))
        }
        m["equivalence"] = json!(
            (0..j.repetitions).all(|rep| s.meta["parity"][format!("{rep}-{}", cases[i].0)] == true)
        );
        s.emit(
            j,
            i,
            &arm,
            cases[i].0,
            cases[i].0,
            m,
            json!({"samples":samples}),
        )?
    }
    Ok(())
}
fn selective(s: &mut Session<'_>, j: &Job) -> Result<()> {
    let mut b = Block::open(s, j, "native")?;
    for (i, q) in fixtures::tasks()?.into_iter().enumerate() {
        let task = exec::TaskRequest::text(&q.prompt);
        let route = exec::route(task, &b.c);
        let det = route.policy == exec::Policy::Deterministic;
        for offset in 0..3 {
            let arm = &j.conditions[(i + offset) % 3];
            b.c.inference.max_output_tokens = if arm == "direct16" { 16 } else { q.max_tokens };
            let cfg = b.c.clone();
            let mut timing = Value::Null;
            let mut tokens = 0;
            let mut calls = 0;
            let mut generated = None;
            let key = format!("{arm}-{}", q.id);
            let mut invoke = |prompt: &str, _: Instant| -> Result<exec::Generation> {
                ensure!(calls == 0, "unexpected extra generation");
                calls += 1;
                let g = b.call(s, &key, prompt, None)?;
                tokens = g.tokens.unwrap_or(0);
                generated = g.text.clone();
                timing = g.diagnostics.clone();
                Ok(g)
            };
            let t = Instant::now();
            let (text, truncated) = if arm == "selective" {
                let result = exec::run(task, &cfg, s.cancel, &mut invoke);
                ensure!(
                    matches!(
                        result.status,
                        exec::Status::Completed | exec::Status::Truncated
                    ),
                    "incomplete selective task {} {:?}",
                    q.id,
                    result.trace.reason
                );
                (
                    if result.status == exec::Status::Truncated {
                        generated.unwrap_or_default()
                    } else {
                        result
                            .output
                            .as_ref()
                            .map(exec::display)
                            .unwrap_or_default()
                    },
                    result.status == exec::Status::Truncated,
                )
            } else {
                let g = invoke(&q.prompt, s.end)?;
                (g.text.unwrap_or_default(), g.state == State::Truncated)
            };
            let ns = t.elapsed().as_nanos();
            let quality = q.validate(&text);
            let family = if i < 12 {
                "baseline"
            } else if det {
                "tool"
            } else {
                "model"
            };
            s.emit(j,i,arm,&q.id,family,json!({"quality":quality,"ns":ns,"calls":calls,"avoided":1-calls,"tokens":tokens,"prompt_tokens":if calls==0{json!(0)}else{timing["prompt_eval_count"].clone()},"truncated":truncated,"failed":false}),json!({"route":route,"class":if det{"tool"}else{"model"},"output":ir::hash(text)}))?
        }
    }
    Ok(())
}
fn strict(q: &Sample, raw: &str, ev: &[ir::Evidence], complete: bool) -> bool {
    if !complete {
        return false;
    }
    if q.target != Target::Facts {
        return raw.trim() == "UNKNOWN";
    }
    let cit = ir::citations(raw, ev);
    cit.valid
        && raw.trim() == format!("{} {}", q.answer.join(", "), cit.cited.join(" "))
        && q.required.iter().all(|path| {
            ev.iter()
                .any(|e| &e.chunk.path == path && cit.cited.contains(&e.citation))
        })
}
fn score(q: &Sample, raw: &str, ev: &[ir::Evidence], complete: bool) -> Result<Value> {
    let mut cand = verify::grounded(&q.query, raw, ev, false);
    if !complete {
        cand.state = verify::Completion::Truncated
    }
    let checked = verify::verify(&cand)?;
    let recovery = if complete && checked.accepted.is_none() {
        verify::recover_value(&cand)
    } else {
        None
    };
    let accepted = checked.accepted.as_deref();
    let recovered = accepted.or_else(|| recovery.as_ref()?.accepted.as_deref());
    let facts = q.target == Target::Facts;
    let pass = strict(q, raw, ev, complete);
    let cited = ir::citations(raw, ev);
    let clean = cited
        .cited
        .iter()
        .fold(raw.to_string(), |s, l| s.replace(l, ""));
    let plain = clean.trim().trim_end_matches('.').trim();
    let normalize = |v: &str| v.split_whitespace().collect::<String>().to_lowercase();
    let normalized = if facts {
        normalize(plain) == normalize(&q.answer.join(","))
    } else {
        plain.eq_ignore_ascii_case("unknown")
    };
    let unknown = raw.trim() == "UNKNOWN" && complete;
    let answered = complete && !raw.trim().is_empty() && !raw.trim().starts_with("UNKNOWN");
    let format = complete
        && (unknown || (answered && cited.covered && cited.valid && raw.trim().ends_with(']')));
    let verified = accepted.is_some_and(|v| strict(q, v, ev, complete));
    let post = recovered.is_some_and(|v| strict(q, v, ev, complete));
    let mut v = json!({"quality":pass,"strict_fact":facts.then_some(pass),"normalized":normalized&&complete,"format":format,"citation_valid":answered.then_some(cited.valid&&cited.covered),"verified_support":checked.cited_support,"correct_abstain":(!facts).then_some(unknown),"false_abstain":facts.then_some(unknown),"unsupported_answer":(q.target==Target::Unsupported).then_some(answered),"answered":answered,"truncated":!complete,"failed":false});
    for (name, text, ok) in [
        ("checked", accepted, verified),
        ("recovery", recovered, post),
    ] {
        v[format!("{name}_strict")] = json!(ok);
        v[format!("{name}_accepted")] = json!(text.is_some());
        v[format!("{name}_risk")] = json!(text.map(|_| !ok));
        v[format!("{name}_rejected")] = json!(text.is_none());
    }
    v["rescued"] = json!(!verified && post);
    v["extra_calls"] = json!(0);
    Ok(v)
}
fn qa(s: &mut Session<'_>, j: &Job) -> Result<()> {
    let (model, _) = s.frozen()?;
    s.meta["policy"] = json!(fingerprint(&model));
    let docs = fixtures::corpus("test")?.0;
    let idx = offline::build(s, "test", &docs, None)?;
    let history = data::load(s.spec.dataset.unwrap(), "test")?;
    let mut b = Block::open(s, j, "native")?;
    let l = data::limits();
    for (i, q) in fixtures::qa()?.iter().enumerate() {
        let row = data::matrix(&idx, q.clone(), "test")?;
        ensure!(
            history.iter().any(|r| r.query_hash == row.query_hash
                && r.ranking == row.ranking
                && r.x == row.x),
            "candidate replay mismatch"
        );
        let decision = model
            .ridge
            .decide(&row.x, row.eligible, Some(model.margin))?;
        let probe = evidence::probe(&idx, &row.hits, q, &l)?;
        let any = row
            .choices()
            .any(|k| row.cells[k].as_ref().unwrap().outcome.complete == Some(true));
        let gold_hits = idx
            .chunks
            .iter()
            .enumerate()
            .filter(|(_, c)| q.required.contains(&c.path))
            .map(|(index, _)| ir::Hit {
                index,
                rank: 1,
                score: 1.,
                components: [None, None, None],
            })
            .collect::<Vec<_>>();
        let gold = evidence::probe(&idx, &gold_hits, q, &l)?;
        let mut order = ["mmr", "learned", "gold"];
        if i % 6 >= 3 {
            order.reverse()
        }
        order.rotate_left(i / 6);
        for arm in order {
            s.check()?;
            let start = Instant::now();
            let (ev, skip) = if arm == "gold" {
                if gold.as_ref().is_some_and(|p| p.witness.is_none()) {
                    s.emit(
                        j,
                        i,
                        arm,
                        &q.group,
                        &q.family,
                        json!({"quality":null,"complete":false,"gold_infeasible":true,"calls":0}),
                        json!({"stage":"infeasible","reason":gold.as_ref().unwrap().reason}),
                    )?;
                    continue;
                }
                (
                    gold.as_ref()
                        .and_then(|p| p.witness.clone())
                        .unwrap_or_default(),
                    false,
                )
            } else {
                let action = if arm == "mmr" {
                    Action::Mmr
                } else {
                    decision.selected.context("no policy action")?
                };
                let (lim, opt) = apply(action, &l);
                let sel = idx.optimize(
                    &row.hits,
                    &q.query,
                    &lim,
                    data::budget(q),
                    &opt,
                    Default::default(),
                )?;
                (sel.documents, sel.report.abstain)
            };
            let prompt = context::render(&q.query, &ev, &[], Default::default());
            ensure!(
                prompt.len() <= data::budget(q).allowance()?,
                "QA over budget"
            );
            let (raw, complete, timing) = if skip {
                ("UNKNOWN".into(), true, Value::Null)
            } else {
                let g = b.call(s, &format!("{i}-{arm}"), &prompt, None)?;
                (
                    g.text.unwrap_or_default(),
                    g.state == State::Completed,
                    g.diagnostics,
                )
            };
            let mut metrics = score(q, &raw, &ev, complete)?;
            let selected = q
                .required
                .iter()
                .all(|p| ev.iter().any(|e| e.chunk.path == *p));
            metrics["complete"] = json!((!q.required.is_empty()).then_some(selected));
            metrics["available"] = json!(probe.as_ref().map(|p| p.retrieved));
            metrics["calls"] = json!(usize::from(!skip));
            metrics["prompt"] = json!(prompt.len());
            metrics["tokens"] = if skip {
                json!(0)
            } else {
                timing["eval_count"].clone()
            };
            metrics["prompt_tokens"] = if skip {
                json!(0)
            } else {
                timing["prompt_eval_count"].clone()
            };
            metrics["ns"] = json!(start.elapsed().as_nanos());
            let mut detail = evidence::diagnose(probe.as_ref(), any, selected);
            if arm == "gold" {
                detail["stage"] = json!(if q.required.is_empty() {
                    "unsupported"
                } else {
                    "complete"
                })
            }
            detail["final_stage"] = if detail["stage"] == "complete" {
                json!(if metrics["quality"] == true
                    && (q.target == Target::Conflict || metrics["verified_support"] == true)
                {
                    "success"
                } else {
                    "generation_or_verification"
                })
            } else {
                detail["stage"].clone()
            };
            detail["selector_abstained"] = json!(skip);
            detail["ranking"] = json!(row.ranking);
            detail["sources"] = json!(ev.iter().map(|e| &e.chunk.path).collect::<Vec<_>>());
            detail["raw"] = json!(raw);
            s.emit(j, i, arm, &q.group, &q.family, metrics, detail)?
        }
    }
    Ok(())
}
