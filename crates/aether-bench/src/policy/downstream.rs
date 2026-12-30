use super::*;
use aether_execution::{self as exec, verification as v};
use aether_inference::{InferenceEngine, RuntimeBackend, State};
use data::{Row, budget, limits};
use ir::{
    Index, Mode,
    policy::{Frozen, apply},
};
use std::hint::black_box;

pub fn overhead(
    c: &Config,
    dir: &Path,
    path: &Path,
    rows: &[Row],
    a: &Artifact,
    cancel: &Cancellation,
) -> Result<Value> {
    let idx = Index::open(&data::db(dir, "test"), None)?;
    let mut timings = BTreeMap::<&str, Vec<f64>>::new();
    let mut add = |key, ns| timings.entry(key).or_default().push(ns as f64);
    for _ in 0..100 {
        let t = Instant::now();
        black_box(Artifact::load(path, &ir::policy::identity())?);
        add("load", t.elapsed().as_nanos())
    }
    let request = exec::Retrieval {
        index: &idx,
        provider: None,
        limits: limits(),
        mode: Mode::Lexical,
        ask: false,
        context: None,
        memory: None,
        frozen: Some(Frozen {
            model: a.clone(),
            shadow: false,
        }),
    };
    let mut dp = 0;
    for i in 0..1000 {
        ensure!(!cancel.requested(), "cancelled");
        let r = &rows[i % rows.len()];
        let q = &r.sample.query;
        let adv = black_box(request.frozen.as_ref().unwrap().recommend(
            &idx,
            q,
            &r.hits,
            &request.limits,
            budget(&r.sample),
            Mode::Lexical,
        )?);
        add("features", adv.feature_ns);
        add("eligible", adv.eligibility_ns);
        add("total_decision", adv.total_ns);
        let d = adv.decision;
        add("normalize", d.normalize_ns);
        add("predict", d.predict_ns);
        add("uncertainty", d.uncertainty_ns);
        add("select", d.select_ns);
        add(
            "numeric",
            d.normalize_ns + d.predict_ns + d.uncertainty_ns + d.select_ns,
        );
        let (l, o) = apply(d.selected.context("missing choice")?, &request.limits);
        let t = Instant::now();
        let s = idx.optimize(&r.hits, q, &l, budget(&r.sample), &o, Default::default())?;
        add("optimize", t.elapsed().as_nanos());
        dp = dp.max(black_box(s.report.dp_bytes));
        let mut cfg = c.clone();
        cfg.graph.max_input_bytes = r.sample.budget;
        cfg.inference.max_output_tokens = 48;
        let result = request.run(
            q,
            &cfg,
            cancel,
            &mut |_, _| anyhow::bail!("unexpected inference"),
            Instant::now(),
        );
        ensure!(
            result.trace.calls == 0
                && result.trace.advice.is_some()
                && result.status == exec::Status::Completed,
            "search route failed: {:?}",
            result.trace.reason
        );
        add("routed_search", result.trace.total_ns as u128);
    }
    Ok(
        json!({"ns":timings.into_iter().map(|(k,v)|(k,describe(v))).collect::<BTreeMap<_,_>>(),"peak_dp_bytes":dp,"artifact_bytes":fs::metadata(path)?.len(),"coefficient_bytes":a.ridge.heads.iter().map(|h|h.beta.len()*8).sum::<usize>(),"factor_bytes":7*(a.ridge.width+1).pow(2)*8}),
    )
}
pub fn qa(
    c: &Config,
    dir: &Path,
    rows: &[Row],
    a: &Artifact,
    fixed: usize,
    cancel: &Cancellation,
    log: &mut File,
) -> Result<Value> {
    ensure!(
        c.inference.backend == "native"
            && !c.native.prefix_cache
            && !c.native.exact_fit
            && c.inference.context_length == 2048
            && c.inference.max_output_tokens == 48
            && c.inference.temperature == 0.
            && c.inference.seed == 42
            && !c.execution.stream,
        "use native, 2048 context, 48 samples, default seed, no streaming, exact fit or cache"
    );
    let idx = Index::open(&data::db(dir, "test"), None)?;
    let mut backend = RuntimeBackend::new(c)?;
    let meta = backend.discover_until(exec::deadline(c, Instant::now()), cancel.clone())?;
    ensure!(
        meta.model.digest.as_deref() == Some(crate::historical_digest(c)),
        "unexpected GGUF"
    );
    let mut engine = InferenceEngine::new(&mut backend, c, 55, 2640)?;
    let warm = exec::generate(
        c,
        &mut engine,
        "Return only OK.",
        exec::deadline(c, Instant::now()),
        cancel.clone(),
    )?;
    line(
        log,
        &json!({"warmup":true,"metadata":meta,"diagnostics":warm.diagnostics,"resources":warm.resources}),
    )?;
    ensure!(warm.state == State::Completed, "warmup failed");
    let mut summary = BTreeMap::<&str, Vec<Value>>::new();
    let families = [
        "lookup",
        "identifier",
        "paraphrase",
        "multiple",
        "unsupported",
        "conflict",
    ];
    let f = Frozen {
        model: a.clone(),
        shadow: false,
    };
    for round in 0..18 {
        let family = families[round % 6];
        let r = rows
            .iter()
            .filter(|r| r.sample.family == family)
            .nth(round)
            .context("missing QA sample")?;
        let s = &r.sample;
        let q = &s.query;
        let l = limits();
        let b = budget(s);
        let mut order = ["fixed", "adaptive", "learned"];
        if round % 6 >= 3 {
            order.reverse()
        }
        order.rotate_left((round / 6) % 3);
        for label in order {
            ensure!(!cancel.requested(), "cancelled");
            let t = Instant::now();
            let action = match label {
                "fixed" => ACTIONS[fixed],
                "adaptive" => Action::Adaptive,
                _ => f
                    .recommend(&idx, q, &r.hits, &l, b, Mode::Lexical)?
                    .decision
                    .selected
                    .context("no recommendation")?,
            };
            let (lim, opt) = apply(action, &l);
            let selection = idx.optimize(&r.hits, q, &lim, b, &opt, Default::default())?;
            let cell = r.cells[action as usize].as_ref().unwrap();
            let ev = &selection.documents;
            ensure!(
                ev.iter().map(|e| &e.chunk.path).eq(cell.selected.iter())
                    && selection.prompt.len() == cell.prompt,
                "candidate replay mismatch"
            );
            let abstained = selection.report.abstain;
            let mut diag = Value::Null;
            let mut peak = None;
            let mut complete = true;
            let raw = if abstained {
                "UNKNOWN".into()
            } else {
                let g = exec::generate(
                    c,
                    &mut engine,
                    &selection.prompt,
                    exec::deadline(c, t),
                    cancel.clone(),
                )?;
                peak = g.resources.sampled_peak_aether_working_set_bytes;
                diag = g.diagnostics;
                if !matches!(g.state, State::Completed | State::Truncated) {
                    line(
                        log,
                        &json!({"failed":true,"query":r.query_hash,"label":label,"diagnostics":diag}),
                    )?;
                    anyhow::bail!("QA generation failed")
                }
                complete = g.state == State::Completed;
                g.text.unwrap_or_default()
            };
            let verification = v::verify(&v::Candidate {
                question: q.clone(),
                answer: raw.clone(),
                state: if complete {
                    v::Completion::Complete
                } else {
                    v::Completion::Truncated
                },
                evidence: ev
                    .iter()
                    .map(|e| v::Source {
                        label: e.citation.clone(),
                        text: e.chunk.text.clone(),
                        ..Default::default()
                    })
                    .collect(),
                ..Default::default()
            })?;
            let cit = ir::citations(&raw, ev);
            let unknown = complete && raw.trim() == "UNKNOWN";
            let answered = complete && !raw.trim().is_empty() && !raw.trim().starts_with("UNKNOWN");
            let facts = s.target == Target::Facts;
            let value = raw.trim();
            let expected = s.answer.join(", ");
            let supported = s.required.iter().all(|p| {
                ev.iter()
                    .any(|e| &e.chunk.path == p && cit.cited.contains(&e.citation))
            });
            let strict = if facts {
                answered
                    && value == format!("{} {}", expected, cit.cited.join(" "))
                    && cit.valid
                    && supported
            } else {
                unknown
            };
            let record = json!({"query":r.query_hash,"rank":r.ranking,"round":round,"family":family,"label":label,"action":action,"target":s.target,"answer":raw,"expected":expected,"strict":strict,"facts":facts,"abstain":unknown,"answered":answered,"cited":answered&&cit.valid&&cit.covered,"verified":verification.cited_support,"finding":verification.outcome,"complete":cell.outcome.complete,"calls":usize::from(!abstained),"prompt_bytes":cell.prompt,"prompt_tokens":diag["timings"]["prompt_eval_count"],"generated":diag["timings"]["eval_count"],"peak":peak,"ns":t.elapsed().as_nanos(),"diagnostics":diag});
            line(log, &record)?;
            summary.entry(label).or_default().push(record);
        }
    }
    let mut totals = json!({});
    for (label, rs) in summary {
        let count = |field: &str| rs.iter().filter(|r| r[field] == true).count();
        let sum = |field: &str| rs.iter().filter_map(|r| r[field].as_u64()).sum::<u64>();
        totals[label] = json!({"n":rs.len(),"strict":count("strict"),"facts":count("facts"),"strict_facts":rs.iter().filter(|r|r["facts"]==true&&r["strict"]==true).count(),"correct_abstain":rs.iter().filter(|r|r["facts"]==false&&r["abstain"]==true).count(),"false_abstain":rs.iter().filter(|r|r["facts"]==true&&r["abstain"]==true).count(),"complete":count("complete"),"required":rs.iter().filter(|r|!r["complete"].is_null()).count(),"answered":count("answered"),"cited":count("cited"),"verified":count("verified"),"prompt_bytes":sum("prompt_bytes"),"prompt_tokens":sum("prompt_tokens"),"generated":sum("generated"),"calls":sum("calls"),"ns":sum("ns"),"peak":rs.iter().filter_map(|r|r["peak"].as_u64()).max()});
    }
    Ok(totals)
}
