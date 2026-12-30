//! Labels live only in the evaluation harness.
use super::*;
use exec::agents::Options;
use exec::verification as v;
const DATA: &str = include_str!("../../../fixtures/verification/v1.json");
pub(super) fn plan(name: &str) -> Option<Value> {
    let (n, calls) = match name {
        "verification" | "citation-support" | "mutations" => (210, 0),
        "agent-overhead" => (6, 0),
        "verified-qa" => (15, 30),
        "recovery" => (8, 8),
        _ => return None,
    };
    Some(
        json!({"experiment":name,"cases":n,"rule":v::VERSION,"extractor":v::VERSION,"dataset":ir::hash(DATA),"max_calls_excluding_warmup":calls,"warmup":usize::from(calls>0),"order":"fixture order; paired replay","recovery":"one expansion and at most one regeneration","types":["integer","decimal","identifier","boolean","span","json","assignment","quantity"]}),
    )
}
fn rate(n: usize, d: usize) -> Option<f64> {
    (d > 0).then(|| n as f64 / d as f64)
}
fn percentiles(mut ns: Vec<u128>) -> Value {
    ns.sort_unstable();
    json!({"median_ns":ns[ns.len()/2],"p95_ns":ns[(ns.len()*95).div_ceil(100)-1]})
}
fn metrics(rows: &[Value]) -> Value {
    let mut matrix = BTreeMap::<String, BTreeMap<String, usize>>::new();
    let mut categories = BTreeMap::<String, [usize; 2]>::new();
    for r in rows {
        *matrix
            .entry(r["expected"].as_str().unwrap().into())
            .or_default()
            .entry(r["actual"].as_str().unwrap().into())
            .or_default() += 1;
        let t = categories
            .entry(r["category"].as_str().unwrap().into())
            .or_default();
        t[0] += usize::from(r["actual"] != "Supported");
        t[1] += 1;
    }
    let mut scores = json!({});
    let mut sum = 0.;
    for (k, row) in &matrix {
        let tp = *row.get(k).unwrap_or(&0);
        let pos = row.values().sum();
        let pred = matrix.values().filter_map(|v| v.get(k)).sum();
        let f = rate(2 * tp, pos + pred);
        sum += f.unwrap_or_default();
        scores[k] = json!({"precision":rate(tp,pred),"recall":rate(tp,pos),"f1":f});
    }
    let count = |f: fn(&Value) -> bool| rows.iter().filter(|v| f(v)).count();
    let good = count(|r| r["expected"] == "Supported");
    let bad = rows.len() - good;
    let mut policies = json!({});
    for k in ["label", "support", "accepted"] {
        let n = rows.iter().filter(|r| r[k] == true).count();
        let hits = rows
            .iter()
            .filter(|r| r[k] == true && r["expected"] == "Supported")
            .count();
        policies[k] = json!({"accepted":n,"incorrect_accepted":n-hits,"correct_rejected":good-hits,"false_acceptance":rate(n-hits,bad),"false_rejection":rate(good-hits,good),"risk":rate(n-hits,n),"coverage":rate(n,rows.len())});
    }
    let mut latency = json!({});
    for k in ["label_ns", "support_ns", "ns"] {
        latency[k] = percentiles(
            rows.iter()
                .map(|r| u128::from(r[k].as_u64().unwrap()))
                .collect(),
        )
    }
    json!({"n":rows.len(),"confusion":matrix,"classes":scores,"macro_f1":sum/matrix.len() as f64,"coverage":rate(count(|r|r["actual"]=="Supported"||r["actual"]=="Contradicted"),rows.len()),"unverifiable":rate(count(|r|r["actual"]=="Unverifiable"),rows.len()),"valid_reference_rate":rate(count(|r|r["label"]==true),rows.len()),"citation_support":rate(count(|r|r["support"]==true),rows.len()),"policies":policies,"rejected_and_total":categories,"latency":latency,"language_calls":0,"model_initializations":0})
}
fn correctness(t: &mut Trial<'_>, name: &str) -> Result<Value> {
    let cases: Vec<Value> = serde_json::from_str(DATA)?;
    let mut results = json!({});
    for split in ["development", "held-out"] {
        let mut rows = vec![];
        for (i, item) in cases
            .iter()
            .enumerate()
            .filter(|(_, r)| r["split"] == split)
        {
            if name == "mutations" && item["mutation"] != true && item["expected"] != "Supported" {
                continue;
            }
            t.check()?;
            let input: v::Candidate = serde_json::from_value(item["input"].clone())?;
            let start = Instant::now();
            let l = ir::check_labels(
                &input.answer,
                input.evidence.iter().map(|x| x.label.as_str()).collect(),
            );
            let label_ns = start.elapsed().as_nanos();
            let start = Instant::now();
            let mut local = input.clone();
            local.evidence.retain(|s| l.cited.contains(&s.label));
            let partial = v::verify(&local)?;
            let support_ns = start.elapsed().as_nanos();
            let report = v::verify(&input)?;
            let row = json!({"id":i,"split":split,"category":item["category"],"expected":item["expected"],"actual":report.outcome,"label":l.valid&&l.covered,"support":partial.cited_support&&partial.format_valid&&partial.state==v::Completion::Complete,"accepted":report.accepted.is_some(),"label_ns":label_ns,"support_ns":support_ns,"ns":report.duration_ns,"report":report,"calls":0});
            line(&mut t.log, &row)?;
            rows.push(row)
        }
        results[split] = metrics(&rows);
    }
    Ok(results)
}
fn overhead(t: &mut Trial<'_>, idx: &Index) -> Result<Value> {
    let mut results = json!({});
    let c = t.c;
    for (kind, text) in [
        ("arithmetic", "Calculate (32 * 12) - 36"),
        ("statistics", "Calculate the mean of [7, 8, 9]"),
        (
            "construction",
            r#"{"task":{"op":"construct","fields":{"x":1}}}"#,
        ),
        (
            "lookup",
            r#"{"task":{"op":"lookup","key":"a","entries":{"a":3}}}"#,
        ),
        ("retrieval", "Mavora battery"),
        (
            "evidence",
            "What is the battery authorization code at Mavora?",
        ),
    ] {
        let q = exec::TaskRequest {
            input: text,
            structured: text.starts_with('{'),
            deterministic_only: true,
        };
        let retrieval = exec::Retrieval {
            frozen: None,
            index: idx,
            provider: None,
            mode: Mode::Lexical,
            ask: false,
            limits: Limits::default(),
            memory: None,
            context: None,
        };
        let search = matches!(kind, "retrieval" | "evidence");
        let mut times: [Vec<u128>; 3] = Default::default();
        let mut validation: [Vec<u128>; 3] = Default::default();
        let mut checks = Vec::new();
        let tool = if q.structured {
            Some(serde_json::from_value::<exec::Tool>(
                serde_json::from_str::<Value>(text)?["task"].clone(),
            )?)
        } else {
            None
        };
        for i in 0..105 {
            t.check()?;
            for offset in 0..3 {
                let arm = (i + offset) % 3;
                let mut none = |_: &str, _| anyhow::bail!("unexpected model");
                let start = Instant::now();
                let mut validate = 0;
                if arm == 0 {
                    if search {
                        let hits = idx.rank(
                            Mode::Lexical,
                            text,
                            None,
                            &retrieval.limits,
                            &mut Times::default(),
                        )?;
                        let ev = idx.select(&hits, &retrieval.limits)?;
                        idx.verify(&ev)?;
                        std::hint::black_box(ev);
                    } else if let Some(tool) = &tool {
                        std::hint::black_box(tool.prepare()?.0.execute()?);
                    } else if kind == "statistics" {
                        std::hint::black_box(exec::tools::Summary::compute(&[7., 8., 9.])?);
                    } else {
                        std::hint::black_box(
                            exec::arithmetic::Expression::parse("(32 * 12) - 36")?.evaluate()?,
                        );
                    }
                } else {
                    let r = if arm == 2 {
                        exec::coordinated(
                            q,
                            c,
                            &t.cancel,
                            &mut none,
                            search.then_some(&retrieval),
                            start,
                            Options::default(),
                        )
                    } else if search {
                        retrieval.run(text, c, &t.cancel, &mut none, start)
                    } else {
                        exec::run(q, c, &t.cancel, &mut none)
                    };
                    ensure!(
                        r.status == exec::Status::Completed && r.trace.calls == 0,
                        "invalid overhead workload {kind}"
                    );
                    validate = r.trace.validation_ns;
                    if arm == 2 && kind == "evidence" {
                        let es: Vec<ir::Evidence> = serde_json::from_value(
                            r.output.context("missing")?["original"]["evidence"].clone(),
                        )?;
                        let check = v::verify(&v::grounded(text, "F91598 [S1]", &es, false))?;
                        if i >= 5 {
                            checks.push(check.duration_ns)
                        }
                    }
                }
                let ns = start.elapsed().as_nanos();
                if i >= 5 {
                    times[arm].push(ns);
                    validation[arm].push(validate.into())
                }
                line(
                    &mut t.log,
                    &json!({"kind":kind,"arm":arm,"rep":i,"warmup":i<5,"ns":ns,"validation_ns":validate,"calls":0}),
                )?;
            }
        }
        let [base, graph, audit] = times.map(percentiles);
        let med = |x: &Value| x["median_ns"].as_i64().unwrap();
        results[kind] = json!({"direct":base,"graph":graph,"verified":audit,"validation":validation.map(percentiles),"verification":(!checks.is_empty()).then(||percentiles(checks)),"coordination_delta_ns":med(&graph)-med(&base),"verification_delta_ns":med(&audit)-med(&graph),"relative":(med(&graph)>0).then(||(med(&audit)-med(&graph)) as f64/med(&graph) as f64),"calls":0,"model_initializations":0});
    }
    Ok(results)
}

fn replayed(answer: &str) -> exec::Generation {
    exec::Generation {
        text: Some(answer.into()),
        state: State::Completed,
        attempted: true,
        tokens: Some(0),
        diagnostics: Value::Null,
        resources: Default::default(),
    }
}
fn evaluate(rows: &[Value]) -> Value {
    let mut out = json!({});
    for arm in [
        "original",
        "verified",
        "projection",
        "expanded",
        "regenerated",
    ] {
        let mut n = 0;
        let mut facts = 0;
        let mut correct = 0;
        let mut fp = 0;
        let mut abstain = 0;
        let mut false_abstain = 0;
        let mut positives = 0;
        let mut recovered = 0;
        let mut degraded = 0;
        let mut rejected = 0;
        let mut false_rejected = 0;
        let mut ns = 0u64;
        let mut added_ns = 0u64;
        let mut attempts = 0;
        let mut unnecessary = 0;
        let mut additional_calls = 0u64;
        let mut additional_tokens = 0u64;
        let mut bytes = 0u64;
        for r in rows {
            let a = &r[arm];
            let ok = a == &r["expected"];
            let abst = a == "UNKNOWN";
            let pos = r["expected"] != "UNKNOWN";
            let was = r["original"] == r["expected"];
            n += 1;
            positives += usize::from(pos);
            correct += usize::from(ok);
            facts += usize::from(pos && ok);
            fp += usize::from(!abst && !ok);
            abstain += usize::from(!pos && abst);
            false_abstain += usize::from(pos && abst);
            recovered += usize::from(!was && ok);
            degraded += usize::from(was && !ok);
            rejected += usize::from(!was && abst && r["original"] != "UNKNOWN");
            false_rejected += usize::from(was && pos && abst);
            let elapsed = r["elapsed"][arm].as_u64().unwrap_or_default();
            ns += elapsed;
            added_ns +=
                elapsed.saturating_sub(r["elapsed"]["original"].as_u64().unwrap_or_default());
            if matches!(arm, "expanded" | "regenerated") && r["recovery_attempt"] == true {
                attempts += 1;
                unnecessary += usize::from(was);
                bytes += r["additional_bytes"].as_u64().unwrap_or_default();
            }
            if arm == "regenerated" {
                additional_calls += r["additional_calls"].as_u64().unwrap_or_default();
                additional_tokens += r["additional_tokens"].as_u64().unwrap_or_default();
            }
        }
        let answered = n - abstain - false_abstain;
        out[arm] = json!({"n":n,"correct":correct,"facts":facts,"answerable":positives,"correct_abstentions":abstain,"incorrect_abstentions":false_abstain,"correct_abstention_rate":rate(abstain,n-positives),"incorrect_abstention_rate":rate(false_abstain,positives),"coverage":rate(answered,n),"risk":rate(fp,answered),"recovered":recovered,"degraded":degraded,"net":recovered as i64-degraded as i64,"rejected_errors":rejected,"rejected_correct":false_rejected,"total_ns":ns,"additional_ns":added_ns,"attempts":attempts,"initially_correct_attempts":unnecessary,"additional_bytes":bytes,"additional_calls":additional_calls,"additional_tokens":additional_tokens,"incremental_ns_per_recovered":(recovered>0).then(||added_ns/recovered as u64)});
    }
    out
}
fn generation(t: &mut Trial<'_>, name: &str, idx: &Index, queries: &[Query]) -> Result<Value> {
    let c = t.c;
    let controlled = name == "recovery";
    let fixture: Value =
        serde_json::from_str(include_str!("../../../fixtures/verification/recovery.json"))?;
    let mut backend = RuntimeBackend::new(c)?;
    let meta = backend.discover_until(exec::deadline(c, Instant::now()), t.cancel.clone())?;
    ensure!(
        meta.model.digest.as_deref() == Some(crate::historical_digest(c))
            && c.inference.max_output_tokens == 48
            && c.inference.context_length == 2048
            && c.inference.seed == 42
            && c.inference.temperature == 0.,
        "use historical llama3.2:3b and --max-tokens 48"
    );
    write_json(&t.dir.join("backend.json"), &meta)?;
    let count = 1 + queries.len() as u64 * if controlled { 1 } else { 2 };
    let mut engine = InferenceEngine::new(&mut backend, c, count, count * 48)?;
    journal(&mut engine, t.dir)?;
    let warm = exec::generate(
        c,
        &mut engine,
        "Return only OK.",
        exec::deadline(c, Instant::now()),
        t.cancel.clone(),
    )?;
    line(
        &mut t.log,
        &json!({"warmup":true,"diagnostics":warm.diagnostics,"resources":warm.resources}),
    )?;
    ensure!(warm.state == State::Completed, "warmup failed");
    let mut rows = vec![];
    for (i, q) in queries.iter().enumerate() {
        t.check()?;
        let case = &fixture["queries"][i];
        let mut limits = Limits::default();
        if controlled {
            limits.top_k = case["width"].as_u64().unwrap() as usize;
            if q.category == "budget" {
                limits.evidence_bytes = 21
            }
        }
        let request = exec::Retrieval {
            frozen: None,
            index: idx,
            provider: t.p,
            mode: if t.p.is_some() {
                Mode::Hybrid
            } else {
                Mode::Lexical
            },
            ask: true,
            context: None,
            memory: None,
            limits,
        };
        let start = Instant::now();
        let mut actual = vec![];
        let mut first = true;
        let result = exec::coordinated(
            exec::TaskRequest::text(&q.text),
            c,
            &t.cancel,
            &mut |prompt, end| {
                if std::mem::take(&mut first) && controlled {
                    return Ok(replayed(case["original"].as_str().unwrap()));
                }
                let g = exec::generate(c, &mut engine, prompt, end, t.cancel.clone())?;
                actual.push(json!({"prompt_hash":ir::hash(prompt),"state":g.state,"tokens":g.tokens,"diagnostics":g.diagnostics,"resources":g.resources}));
                Ok(g)
            },
            Some(&request),
            start,
            Options {
                project: true,
                expand: true,
                regenerate: true,
            },
        );
        let out = result.output.as_ref().unwrap_or(&Value::Null);
        line(
            &mut t.log,
            &json!({"query":i,"category":q.category,"trace":result.trace,"agents":exec::agents::records(&result.trace),"output":out,"real_calls":actual.len(),"generations":actual,"replayed_initial":controlled}),
        )?;
        ensure!(
            result.status == exec::Status::Completed,
            "incomplete request {i}"
        );
        let ev: Vec<ir::Evidence> = serde_json::from_value(out["evidence"].clone())?;
        let raw = out["generation"]["answer"]
            .as_str()
            .context("missing response")?;
        let mut strict = raw.trim().to_owned();
        for l in ir::citations(raw, &ev).cited {
            strict = strict.replace(&l, "")
        }
        let initial = v::grounded(&q.text, raw, &ev, false);
        let check = v::verify(&initial)?;
        let mut projected = initial.clone();
        projected.project = true;
        let projection = v::verify(&projected)?;
        let original = out["recovery"]
            .get("original")
            .unwrap_or(&out["verification"]);
        ensure!(
            original["candidate_hash"] == check.candidate_hash,
            "replay mismatch"
        );
        let expanded = if out.get("retry").is_some() {
            projection.accepted.as_deref()
        } else {
            out["verification"]["accepted"].as_str()
        };
        let base = result
            .trace
            .steps
            .iter()
            .take_while(|s| s.node.op != exec::Op::CheckGrounded)
            .map(|s| s.duration_ns)
            .sum::<u64>()
            + result.trace.routing_ns
            + result.trace.validation_ns
            + result.trace.construction_ns;
        let expansion = result
            .trace
            .steps
            .iter()
            .filter(|s| s.node.op == exec::Op::Expand)
            .map(|s| s.duration_ns)
            .sum::<u64>();
        let row = json!({"query":i,"category":q.category,"expected":q.answer,"original":strict.trim(),"verified":check.accepted.as_deref().unwrap_or("UNKNOWN"),"projection":projection.accepted.as_deref().unwrap_or("UNKNOWN"),"expanded":expanded.unwrap_or("UNKNOWN"),"regenerated":out["verification"]["accepted"].as_str().unwrap_or("UNKNOWN"),"elapsed":{"original":base,"verified":u128::from(base)+check.duration_ns,"projection":u128::from(base)+projection.duration_ns,"expanded":u128::from(base+expansion)+projection.duration_ns,"regenerated":result.trace.total_ns},"additional_bytes":out["recovery"]["additional_bytes"],"additional_calls":usize::from(out.get("retry").is_some()),"additional_tokens":out["retry"]["tokens"],"verification_ns":check.duration_ns,"expansion_ns":expansion,"real_calls":actual.len(),"recovery_attempt":out.get("recovery").is_some()});
        line(&mut t.log, &row)?;
        rows.push(row)
    }
    Ok(json!({"arms":evaluate(&rows),"comparisons":rows}))
}
pub(super) fn run_study(
    t: &mut Trial<'_>,
    name: &str,
    idx: &Index,
    queries: &[Query],
) -> Result<Value> {
    match name {
        "agent-overhead" => overhead(t, idx),
        "verified-qa" | "recovery" => generation(t, name, idx, queries),
        _ => correctness(t, name),
    }
}

/// Replay only known synthetic fixtures. Rebuild the prompt from the frozen sources and check its hash.
pub fn replay(c: &Config, dir: &Path, cancel: Cancellation) -> Result<PathBuf> {
    use std::io::{BufRead, BufReader};
    let path = dir.join("requests.jsonl");
    ensure!(fs::metadata(&path)?.len() <= 67108864, "oversized log");
    let meta: Value = serde_json::from_slice(&fs::read(dir.join("manifest.json"))?)?;
    let name = meta["plan"]["experiment"]
        .as_str()
        .context("missing experiment")?;
    ensure!(
        matches!(
            name,
            "optimizer-qa" | "prompt-compactness" | "context-width"
        ),
        "unexpected fixture"
    );
    let dataset = experiments::dataset(name)?.context("fixture")?;
    let output = c
        .benchmark
        .output_directory
        .join(format!("candidate-replay-{}", Uuid::new_v4()));
    fs::create_dir_all(&output)?;
    let mut log = File::create_new(output.join("requests.jsonl"))?;
    let mut groups = BTreeMap::<String, Vec<Value>>::new();
    let mut ids = HashSet::new();
    for s in BufReader::new(File::open(&path)?).lines() {
        ensure!(!cancel.requested(), "cancelled");
        let row: Value = serde_json::from_str(&s?)?;
        let Some(raw) = row["response"].as_str() else {
            continue;
        };
        let j = row["query"].as_u64().context("missing query")? as usize;
        let arm = row["arm"].as_str().context("missing arm")?;
        ensure!(ids.insert((j, arm.to_string())), "duplicate candidate");
        let q = &dataset.cases[j];
        let question = q["text"].as_str().context("query outside fixture")?;
        let mut evidence = vec![];
        let mut pairs = vec![];
        for (n, p) in row["paths"].as_array().context("paths")?.iter().enumerate() {
            let text = dataset
                .docs
                .get(p.as_str().context("path")?)
                .context("source mismatch")?;
            let label = format!("[S{}]", n + 1);
            pairs.push((label.clone(), text));
            evidence.push(v::Source {
                label,
                text: text.clone(),
                version: ir::hash(text),
                ..Default::default()
            });
        }
        let template = if arm == "compact" {
            ir::context::Template::CompactV1
        } else {
            ir::context::Template::HistoricalV1
        };
        let prompt = format!(
            "{}\nQuestion: {question}\nEvidence: {}",
            ir::context::instructions(template),
            json!(pairs)
        );
        ensure!(
            ir::hash(&prompt) == row["prompt_sha256"],
            "prompt mismatch {j} {arm}"
        );
        let state = if row["calls"] == 0 || row["inference"]["execution"]["state"] == "completed" {
            v::Completion::Complete
        } else {
            v::Completion::Truncated
        };
        let mut candidate = v::Candidate {
            question: question.into(),
            answer: raw.into(),
            evidence,
            state,
            ..Default::default()
        };
        let report = v::verify(&candidate)?;
        candidate.project = true;
        let projection = v::verify(&candidate)?;
        let mut strict = raw.trim().to_owned();
        for label in row["citations"]["cited"].as_array().context("citations")? {
            strict = strict.replace(label.as_str().context("label")?, "")
        }
        ensure!(
            (state == v::Completion::Complete && Some(strict.trim()) == q["answer"].as_str())
                == row["correct"],
            "strict score drift"
        );
        let record = json!({"arm":arm,"query":j,"expected":q["answer"],"raw":raw,"original":strict.trim(),"verified":report.accepted.as_deref().unwrap_or("UNKNOWN"),"projection":projection.accepted.as_deref().unwrap_or("UNKNOWN"),"report":report,"projection_report":projection,"elapsed":{"verified":report.duration_ns,"projection":projection.duration_ns},"calls":0});
        line(&mut log, &record)?;
        groups.entry(arm.into()).or_default().push(record)
    }
    ensure!(!groups.is_empty(), "no saved candidates");
    let mut result = json!({});
    for (k, g) in groups {
        let mut x = evaluate(&g);
        x.as_object_mut()
            .unwrap()
            .retain(|k, _| matches!(k.as_str(), "original" | "verified" | "projection"));
        result[k] = x
    }
    write_json(&output.join("summary.json"), &result)?;
    write_json(
        &output.join("manifest.json"),
        &json!({"source":source_hash(),"rule":v::VERSION,"original":meta,"log_sha256":ir::hash(fs::read(path)?),"executable":ir::hash(fs::read(std::env::current_exe()?)?),"calls":0,"count":ids.len()}),
    )?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn split_and_contract() {
        let cases: Vec<Value> = serde_json::from_str(DATA).unwrap();
        let mut keys = HashSet::new();
        for case in &cases {
            let input: v::Candidate = serde_json::from_value(case["input"].clone()).unwrap();
            assert!(keys.insert(case["input"].to_string()));
            assert!(serde_json::from_value::<v::Candidate>(case.clone()).is_err());
            let got = v::verify(&input).unwrap();
            let again = v::verify(&input).unwrap();
            assert_eq!(got.raw, input.answer);
            assert_eq!(got.outcome, again.outcome);
            assert_eq!(got.candidate_hash, again.candidate_hash);
            if case["split"] == "development" {
                assert_eq!(json!(got.outcome), case["expected"])
            } else {
                assert!(!input.question.contains("Aria") && !input.question.contains("Borin"))
            }
        }
        assert!(keys.len() >= 120);
    }
    #[test]
    fn denominators_and_net() {
        assert_eq!(rate(0, 0), None);
        let data = evaluate(&[
            json!({"original":"4","expected":"4","verified":"UNKNOWN"}),
            json!({"original":"3","expected":"2","verified":"2"}),
        ]);
        assert_eq!(data["verified"]["net"], 0);
        assert_eq!(data["verified"]["coverage"], 0.5);
        assert_eq!(data["verified"]["risk"], 0.0);
        assert!(data["verified"]["correct_abstention_rate"].is_null());
    }
}
