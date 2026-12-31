use super::*;
use data::Sample;
use ir::{
    Index, Mode,
    policy::{apply, room},
};
use stats::median;

pub fn measure(s: &mut Session<'_>, j: &Job) -> Result<()> {
    match j.name.as_str() {
        "routing" | "verification" => controls(s, j),
        "retrieval" => retrieval(s, j),
        _ => selectors(s, j),
    }
}
fn controls(s: &mut Session<'_>, j: &Job) -> Result<()> {
    let routing = j.name == "routing";
    let rows: Vec<Value> = serde_json::from_str(if routing {
        fixtures::ROUTES
    } else {
        fixtures::CHECKS
    })?;
    for (i, r) in rows.iter().take(j.queries.len()).enumerate() {
        s.check()?;
        let mut ns = vec![];
        let mut metrics = Value::Null;
        for _ in 0..j.repetitions {
            if routing {
                let task = exec::TaskRequest {
                    input: r["input"].as_str().context("input")?,
                    structured: r["structured"] == true,
                    deterministic_only: false,
                };
                let t = Instant::now();
                let d = exec::route(task, s.c);
                ns.push(t.elapsed().as_nanos() as u64);
                let det = d.policy == exec::Policy::Deterministic;
                let correct = json!(d.intent) == r["intent"]
                    && r["allowed"].as_array().unwrap().contains(&json!(d.policy));
                let answer = if det && !r["answer"].is_null() {
                    let out = exec::run(task, s.c, s.cancel, &mut |_, _| {
                        anyhow::bail!("unexpected generation")
                    })
                    .output;
                    Some(out.is_some_and(|x| {
                        x == r["answer"] || x.is_number() && x.as_f64() == r["answer"].as_f64()
                    }))
                } else {
                    None
                };
                metrics = json!({"quality":correct,"deterministic":det,"answer":answer,"expected_calls":d.expected_calls,"calls":0})
            } else {
                let candidate = serde_json::from_value(r["input"].clone())?;
                let v = verify::verify(&candidate)?;
                ns.push(v.duration_ns as u64);
                metrics = json!({"quality":json!(v.outcome)==r["expected"],"mutation":r["mutation"],"accepted":v.accepted.is_some(),"support":v.cited_support,"calls":0})
            }
        }
        metrics["ns"] = json!(median(ns.clone()));
        s.emit(
            j,
            i,
            &j.conditions[0],
            &j.queries[i],
            r["category"].as_str().unwrap(),
            metrics,
            json!({"repetitions":ns,"split":r["split"]}),
        )?
    }
    Ok(())
}
pub fn build(
    s: &mut Session<'_>,
    name: &str,
    docs: &[String],
    provider: ir::Provider<'_>,
) -> Result<Index> {
    let root = s.dir.join(name);
    fs::create_dir(&root)?;
    for (i, text) in docs.iter().enumerate() {
        fs::write(root.join(data::source(i)), text)?
    }
    let path = s.dir.join(format!("{name}.sqlite"));
    let t = Instant::now();
    let b = ir::Build {
        root: &root,
        path: &path,
        corpus: name,
        settings: ir::Settings {
            chunk_bytes: 4096,
            ..Default::default()
        },
        provider,
        dry: false,
        rebuild: false,
    }
    .run(|| s.check())?;
    let ns = t.elapsed().as_nanos();
    ensure!(b.failed == 0 && b.committed, "index build failed");
    let idx = Index::open(&path, provider)?;
    ensure!(
        idx.chunks
            .iter()
            .map(|c| &c.path)
            .collect::<BTreeSet<_>>()
            .len()
            == docs.len()
            && (provider.is_some() || idx.chunks.len() == docs.len()),
        "invalid indexed source count"
    );
    s.meta[name] = json!({"build_ns":ns,"storage_bytes":fs::metadata(path)?.len(),"chunks":idx.chunks.len(),"corpus":fingerprint(&docs),"embedding":idx.manifest.embedding,"open_ns":idx.open_ns});
    Ok(idx)
}
fn rank_metrics(s: &Sample, paths: &[&str]) -> Value {
    let rel = &s.required;
    if rel.is_empty() {
        return json!({"quality":null});
    }
    let ranks = paths
        .iter()
        .take(10)
        .enumerate()
        .filter_map(|(i, p)| rel.iter().any(|x| x == p).then_some(i + 1))
        .collect::<Vec<_>>();
    let recall = |k| ranks.iter().filter(|&&r| r <= k).count() as f64 / rel.len() as f64;
    let gain = |r: usize| 1. / ((r + 1) as f64).log2();
    let ndcg = ranks.iter().copied().map(gain).sum::<f64>()
        / (1..=rel.len().min(10)).map(gain).sum::<f64>();
    json!({"quality":ranks.first().map_or(0.,|&i|1./i as f64),"r1":recall(1),"r3":recall(3),"r5":recall(5),"ndcg10":ndcg})
}
fn retrieval(s: &mut Session<'_>, j: &Job) -> Result<()> {
    let (docs, rows) = fixtures::fresh(s.spec.profile == "smoke")?;
    let lex = build(s, "lexical", &docs, None)?;
    let provider = if j.conditions.len() > 1 {
        Some(ir::load(s.spec.weights.unwrap(), s.spec.embedding)?)
    } else {
        None
    };
    let sem = provider
        .as_deref()
        .map(|p| build(s, "semantic", &docs, Some(p)))
        .transpose()?;
    for (i, r) in rows.iter().enumerate() {
        let mut times = BTreeMap::<&str, Vec<(u64, u64)>>::new();
        let mut cached = BTreeMap::new();
        for round in 0..=j.repetitions {
            for offset in 0..j.conditions.len() {
                s.check()?;
                let k = j.conditions[(offset + i + round) % j.conditions.len()].as_str();
                let mode = k.parse::<Mode>().map_err(anyhow::Error::msg)?;
                let (idx, p) = if mode.dense() {
                    (sem.as_ref().unwrap(), provider.as_deref())
                } else {
                    (sem.as_ref().unwrap_or(&lex), None)
                };
                let mut timing = ir::Times::default();
                let t = Instant::now();
                let hits = idx.rank(mode, &r.query, p, &data::limits(), &mut timing)?;
                times
                    .entry(k)
                    .or_default()
                    .push((t.elapsed().as_nanos() as u64, timing.embedding_ns as u64));
                let mut seen = BTreeSet::new();
                let paths = hits
                    .iter()
                    .map(|h| idx.chunks[h.index].path.as_str())
                    .filter(|p| seen.insert(*p))
                    .collect::<Vec<_>>();
                if let Some(old) = cached.insert(k, paths.clone()) {
                    ensure!(old == paths, "unstable retrieval")
                }
            }
        }
        for (k, measurements) in times {
            let paths = &cached[k];
            let mut v = rank_metrics(r, paths);
            v["ns"] = json!(median(measurements[1..].iter().map(|m| m.0).collect()));
            v["embedding_ns"] = json!(median(measurements[1..].iter().map(|m| m.1).collect()));
            v["first_ns"] = json!(measurements[0].0);
            v["cold_ns"] = json!((i == 0).then_some(measurements[0].0));
            v["failed"] = json!(false);
            s.emit(
                j,
                i,
                k,
                &r.group,
                &r.family,
                v,
                json!({"paths":paths,"times":measurements}),
            )?
        }
    }
    Ok(())
}
fn selectors(s: &mut Session<'_>, j: &Job) -> Result<()> {
    let smoke = s.spec.profile == "smoke";
    let set = if smoke { "smoke" } else { &j.name };
    let (docs, rows) = fixtures::corpus(set)?;
    let idx = build(s, set, &docs, None)?;
    let frozen = j
        .conditions
        .iter()
        .any(|k| k == "Learned")
        .then(|| s.frozen())
        .transpose()?;
    let fixed = frozen.as_ref().map_or(4, |x| x.1);
    s.meta["policy"] = json!(frozen.as_ref().map(|x| fingerprint(&x.0)));
    let archive = if matches!(set, "test" | "shift") {
        Some(data::load(s.spec.dataset.unwrap(), set)?)
    } else {
        None
    };
    let mut seed = 42;
    for (i, q) in rows.into_iter().enumerate() {
        s.check()?;
        let row = data::matrix(&idx, q, "independent")?;
        let q = &row.sample;
        if let Some(saved) = &archive {
            let old = saved.get(i).context("missing original row")?;
            ensure!(
                old.ranking == row.ranking
                    && old.query_hash == row.query_hash
                    && old.x == row.x
                    && fingerprint(&old.sample) == fingerprint(q),
                "historical ranking or labels changed"
            );
        }
        let probe = evidence::probe(&idx, &row.hits, q, &data::limits())?;
        let any = row
            .choices()
            .any(|i| row.cells[i].as_ref().unwrap().outcome.complete == Some(true));
        ensure!(
            !any || probe.as_ref().is_some_and(|p| p.witness.is_some()),
            "contradictory feasibility result"
        );
        let advice = frozen
            .as_ref()
            .map(|(a, _)| a.ridge.decide(&row.x, row.eligible, Some(a.margin)))
            .transpose()?;
        let mut choices = vec![];
        for name in &j.conditions {
            let mut l = data::limits();
            let mut b = data::budget(q);
            let ix = match name.as_str() {
                "Proposed" => advice.as_ref().unwrap().initial.context("proposal")? as usize,
                "Learned" => advice.as_ref().unwrap().selected.context("selection")? as usize,
                "depth10" => {
                    l.candidates = 10;
                    4
                }
                "count3" => {
                    l.top_k = 3;
                    4
                }
                "minus128" => {
                    b.max_bytes = b
                        .max_bytes
                        .saturating_sub(128)
                        .max(context::render(&q.query, &[], &[], Default::default()).len() + 1);
                    4
                }
                "plus128" => {
                    b.max_bytes += 128;
                    4
                }
                _ => evaluate::pick(&row, name, fixed, &mut seed),
            };
            let (l, opt) = if ix == 7 {
                (l, context::Options::default())
            } else {
                apply(ACTIONS[ix], &l)
            };
            choices.push((name, ix, l, opt, b, vec![], None));
        }
        let width = choices.len();
        for rep in 0..j.repetitions {
            for offset in 0..width {
                s.check()?;
                let (name, _, l, opt, b, times, last) = &mut choices[(offset + i + rep) % width];
                let start = Instant::now();
                if *name == "Learned" || *name == "Proposed" {
                    let a = &frozen.as_ref().unwrap().0;
                    let available = ir::policy::room(&q.query, *b, &data::limits())?;
                    let x = ir::policy::features(&idx, &q.query, &row.hits, available)?;
                    std::hint::black_box(a.ridge.decide(&x, row.eligible, Some(a.margin))?);
                }
                let hits = &row.hits[..row.hits.len().min(l.candidates)];
                let selection = idx.optimize(hits, &q.query, l, *b, opt, Default::default())?;
                times.push(start.elapsed().as_nanos() as u64);
                *last = Some(selection);
            }
        }
        for (name, ix, l, _, b, times, selection) in choices {
            let selection = selection.unwrap();
            let ev = &selection.documents;
            let paths = ev.iter().map(|e| e.chunk.path.clone()).collect::<Vec<_>>();
            let found = paths.iter().filter(|p| q.required.contains(p)).count();
            let bytes = selection.report.cost.evidence;
            let o = Outcome::new(
                q.target,
                (found, q.required.len(), ev.len()),
                bytes,
                room(&q.query, b, &l)?,
                selection.report.abstain,
            )?;
            let grid = matches!(name.as_str(), "depth10" | "count3" | "minus128" | "plus128");
            if !grid {
                ensure!(
                    row.cells[ix].as_ref().unwrap().selected == paths,
                    "replay differs"
                )
            }
            let reward = o.reward(DEFAULT);
            let mut d = if grid {
                json!({})
            } else {
                evidence::diagnose(probe.as_ref(), any, o.complete == Some(true))
            };
            d["budget"] = json!(b.max_bytes);
            d["ranking"] = json!(row.ranking);
            d["paths"] = json!(paths);
            d["action"] = json!(evaluate::name(ix));
            d["order_ns"] = json!(times);
            if name == "Learned" {
                let a = advice.as_ref().unwrap();
                d["fallback"] = json!(a.fallback);
                d["proposed"] = json!(a.initial);
                d["margin"] = json!(a.margin)
            }
            let measured = json!({"quality":reward,"complete":o.complete,"recall":o.recall,"precision":o.precision,"abstain":o.abstain,"bytes":bytes,"prompt":selection.prompt.len(),"redundancy":data::redundant(ev),"ns":median(times),"regret":(!grid).then(||row.y(row.oracle(),DEFAULT)-reward),"calls":0,"tokens":0,"failed":false});
            s.emit(j, i, name, &q.group, &q.family, measured, d)?
        }
    }
    Ok(())
}
