//! Frozen synthetic retrieval experiments. Labels never enter production ranking.
use crate::{
    runner::{git, journal, line, source_hash, write_json},
    statistics::describe,
};
use aether_core::Config;
use aether_execution as exec;
use aether_inference::{Admission, Cancellation, InferenceEngine, RuntimeBackend, State};
use aether_retrieval::{self as ir, Build, Hit, Index, Limits, Mode, Provider, Settings, Times};
use anyhow::{Context, Result, ensure};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File},
    path::{Path, PathBuf},
    time::Instant,
};
use uuid::Uuid;

#[path = "experiments.rs"]
mod experiments;
#[path = "verification.rs"]
mod verification;
pub use verification::replay;
const CORPUS: &str = include_str!("../../../fixtures/retrieval/v1/corpus.json");
const EVAL: &str = include_str!("../../../fixtures/retrieval/v1/held-out.json");
const QA: &str = include_str!("../../../fixtures/retrieval/v1/qa.json");
const MULTI: &str = include_str!("../../../fixtures/retrieval/v1/multilingual.json");
const LOCK: &str = include_str!("../../../Cargo.lock");
#[derive(Serialize, Deserialize)]
struct Query {
    text: String,
    category: String,
    relevant: Vec<String>,
    answer: Option<String>,
}
pub fn plan(name: &str, dense: bool) -> Value {
    if let Some(p) = verification::plan(name) {
        return p;
    }
    if let Some(p) = experiments::plan(name, dense) {
        return p;
    }
    json!({"experiment":name,"semantic":dense,"settings":Settings::default(),"limits":Limits::default(),"sizes":if name=="retrieval-scaling"{vec![100,1000,10000]}else{vec![]},"seed":42,"order":"fixed corpus and query order; rotate methods by query","generation":name=="grounded-qa","semantic_feature":ir::SEMANTIC})
}
struct Trial<'a> {
    c: &'a Config,
    p: Provider<'a>,
    dir: &'a Path,
    log: File,
    cancel: Cancellation,
}
impl Trial<'_> {
    fn check(&self) -> Result<()> {
        ensure!(!self.cancel.requested(), "cancelled");
        Ok(())
    }
    fn build(&mut self, root: &Path, path: &Path, phase: &str) -> Result<Value> {
        let b = Build {
            root,
            path,
            corpus: "evaluation",
            settings: Default::default(),
            provider: self.p,
            dry: false,
            rebuild: false,
        };
        let (report, resources) = guarded(self.c, || b.run(|| self.check()))?;
        let storage = fs::metadata(path)?.len();
        let m = ir::info(path)?;
        let bytes = m.chunks * m.embedding.as_ref().map_or(0, |x| x.dimension * 4);
        let data = json!({"resources":resources,"phase":phase,"index":m,"report":report,"storage_bytes":storage,"logical_vector_bytes":bytes,"documents_per_s":report.indexed as f64*1e6/report.total_us.max(1) as f64,"embeddings_per_s":report.embedded as f64*1e6/report.embedding_us.max(1) as f64});
        line(&mut self.log, &data)?;
        ensure!(report.failed == 0 && report.committed, "scan failed");
        Ok(data)
    }
    fn quality(&mut self, idx: &Index, queries: &[Query]) -> Result<Value> {
        let mut methods = vec![Mode::Lexical];
        if self.p.is_some() {
            methods.extend([Mode::Dense, Mode::Fused, Mode::Hybrid]);
        }
        let limits = Limits::default();
        let mut groups: BTreeMap<String, Vec<Value>> = BTreeMap::new();
        for (i, q) in queries.iter().enumerate() {
            for j in 0..methods.len() {
                self.check()?;
                let mode = methods[(j + i) % methods.len()];
                let mut times = Times::default();
                let t = Instant::now();
                let hits = idx.rank(mode, &q.text, self.p, &limits, &mut times)?;
                let ns = t.elapsed().as_nanos();
                let paths = unique(idx, &hits);
                let metrics = score(&paths, &q.relevant);
                let row = json!({"query":i,"category":q.category,"mode":mode,"timing":times,"ns":ns,"paths":paths,"scores":metrics,"calls":0});
                line(&mut self.log, &row)?;
                for k in ["overall", &q.category] {
                    groups
                        .entry(format!("{mode:?}/{k}"))
                        .or_default()
                        .push(row.clone())
                }
            }
        }
        let mut summary = json!({});
        for (k, v) in groups {
            let mut group = json!({"n":v.len(),"scored":v.iter().filter(|x|!x["scores"].is_null()).count(),"nonempty":v.iter().filter(|x|x["paths"][0].is_string()).count(),"latency_ns":describe(v.iter().map(|r|r["ns"].as_f64().unwrap()).collect()),"embedding_ns":describe(v.iter().map(|r|r["timing"]["embedding_ns"].as_f64().unwrap()).collect())});
            for metric in ["r1", "r3", "r5", "r10", "p5", "mrr", "ndcg5"] {
                let values = v
                    .iter()
                    .filter_map(|r| r["scores"][metric].as_f64())
                    .collect::<Vec<_>>();
                if !values.is_empty() {
                    group[metric] = json!(values.iter().sum::<f64>() / values.len() as f64)
                }
            }
            summary[k] = group;
        }
        Ok(summary)
    }
    fn scaling(&mut self) -> Result<Value> {
        let mut result = json!({});
        for size in [100, 1000, 10000] {
            self.check()?;
            let root = self.dir.join(format!("scale-{size}"));
            fs::create_dir(&root)?;
            let db = self.dir.join(format!("{size}.sqlite"));
            for i in 0..size {
                if i % 100 == 0 {
                    self.check()?
                }
                let item = [
                    "battery",
                    "reservoir",
                    "cargo",
                    "station",
                    "network",
                    "radio",
                    "sensor",
                ][i % 7];
                fs::write(
                    root.join(format!("s{i}.txt")),
                    format!(
                        "Station {i} records {item} level {} on channel {}.",
                        (i * 17) % 103,
                        i % 41
                    ),
                )?;
            }
            let build = self.build(&root, &db, "scale")?;
            let (idx, opening) = guarded(self.c, || Index::open(&db, self.p))?;
            ensure!(idx.chunks.len() == size, "scale mismatch");
            let mut all: BTreeMap<&str, Vec<f64>> = BTreeMap::new();
            let l = Limits::default();
            let mode = if self.p.is_some() {
                Mode::Hybrid
            } else {
                Mode::Lexical
            };
            for j in 0..=30 {
                self.check()?;
                let query = format!("Station {} channel reading", (j * 37 + 1) % size);
                let mut times = Times::default();
                let t = Instant::now();
                let hits = idx.rank(mode, &query, self.p, &l, &mut times)?;
                let sel = Instant::now();
                let ev = idx.select(&hits, &l)?;
                idx.verify(&ev)?;
                times.evidence_ns = sel.elapsed().as_nanos();
                let ns = t.elapsed().as_nanos();
                line(
                    &mut self.log,
                    &json!({"size":size,"query":query,"cold":j==0,"mode":mode,"ns":ns,"timing":times}),
                )?;
                if j > 0 {
                    for (k, n) in [
                        ("total", ns),
                        ("lexical", times.lexical_ns),
                        ("embedding", times.embedding_ns),
                        ("similarity", times.similarity_ns),
                        ("top_k", times.top_k_ns),
                        ("fusion", times.fusion_ns),
                        ("evidence", times.evidence_ns),
                    ] {
                        all.entry(k).or_default().push(n as f64)
                    }
                }
            }
            let stats = all
                .into_iter()
                .map(|(k, v)| (k, describe(v)))
                .collect::<BTreeMap<_, _>>();
            result[size.to_string()] = json!({"build":build,"opening":opening,"reopen_ns":idx.open_ns,"load_ns":idx.load_ns,"warm_ns":stats});
        }
        Ok(result)
    }
    fn incremental(
        &mut self,
        root: &Path,
        db: &Path,
        docs: &BTreeMap<String, String>,
    ) -> Result<Value> {
        let mut phases = vec![];
        for phase in ["initial", "unchanged", "changed", "added", "deleted"] {
            match phase {
                "changed" => {
                    for (k, text) in docs.iter().take(docs.len() / 10) {
                        fs::write(root.join(k), format!("{text} RevisedRecord"))?
                    }
                }
                "added" => fs::write(
                    root.join("added.md"),
                    "AmberInsertion carries delivery number 739",
                )?,
                "deleted" => fs::remove_file(root.join("added.md"))?,
                _ => (),
            }
            let row = self.build(root, db, phase)?;
            let idx = Index::open(db, self.p)?;
            if phase == "unchanged" {
                ensure!(row["report"]["embedded"] == 0, "unnecessary embeddings")
            }
            let count = |word| -> Result<usize> {
                Ok(idx
                    .rank(
                        Mode::Identifier,
                        word,
                        None,
                        &Default::default(),
                        &mut Times::default(),
                    )?
                    .len())
            };
            if phase == "changed" {
                ensure!(
                    count("RevisedRecord")? == docs.len() / 10,
                    "missing updates"
                )
            }
            if phase == "added" {
                ensure!(count("AmberInsertion")? == 1, "missing addition")
            }
            if phase == "deleted" {
                ensure!(count("AmberInsertion")? == 0, "stale addition")
            }
            if self.p.is_some() {
                for hit in idx.rank(
                    Mode::Dense,
                    "AmberInsertion",
                    self.p,
                    &Default::default(),
                    &mut Times::default(),
                )? {
                    ensure!(
                        phase == "added" || idx.chunks[hit.index].path != "added.md",
                        "stale dense entry"
                    )
                }
            }
            phases.push(row)
        }
        Ok(json!(phases))
    }
}
fn unique(idx: &Index, hits: &[Hit]) -> Vec<String> {
    let mut seen = HashSet::new();
    hits.iter()
        .filter_map(|h| {
            let path = &idx.chunks[h.index].path;
            seen.insert(path).then(|| path.clone())
        })
        .collect()
}
fn score(paths: &[String], positive: &[String]) -> Option<Value> {
    if positive.is_empty() {
        return None;
    }
    let hits = paths
        .iter()
        .enumerate()
        .filter_map(|(i, s)| positive.contains(s).then_some(i + 1))
        .collect::<Vec<_>>();
    let n = |k| hits.iter().filter(|&&x| x <= k).count() as f64;
    let recall = |k| n(k) / positive.len() as f64;
    let gain = |i: usize| 1. / ((i + 1) as f64).log2();
    let dcg = hits
        .iter()
        .filter(|&&x| x <= 5)
        .map(|&i| gain(i))
        .sum::<f64>();
    let ideal = (1..=positive.len().min(5)).map(gain).sum::<f64>();
    Some(
        json!({"r1":recall(1),"r3":recall(3),"r5":recall(5),"r10":recall(10),"p5":n(5)/5.,"mrr":hits.first().map_or(0.,|&n|1./n as f64),"ndcg5":dcg/ideal}),
    )
}

fn guarded<T>(
    c: &Config,
    op: impl FnOnce() -> Result<T>,
) -> Result<(T, aether_telemetry::Resources)> {
    let (value, stats) = aether_telemetry::monitored_with_snapshot(
        c,
        |_| Ok(()),
        |s| {
            let decision = Admission::assess(c, s);
            ensure!(!decision.denied, "memory admission rejected");
            op()
        },
    )?;
    ensure!(stats.sampling_error.is_none(), "telemetry failed");
    Ok((value?, stats))
}
pub fn run(
    c: &Config,
    name: &str,
    weights: Option<&Path>,
    model: &str,
    cancel: Cancellation,
) -> Result<PathBuf> {
    let dir = c
        .benchmark
        .output_directory
        .join(format!("{name}-{}", Uuid::new_v4()));
    fs::create_dir_all(&dir)?;
    eprintln!("Output {}", dir.display());
    let multi = name == "multilingual";
    let raw = if multi { MULTI } else { CORPUS };
    let parsed: Value = serde_json::from_str(raw)?;
    let docs: BTreeMap<String, String> = if multi {
        serde_json::from_value(parsed["corpus"].clone())?
    } else {
        serde_json::from_value(parsed.clone())?
    };
    let queries: Vec<Query> = if multi {
        serde_json::from_value(parsed["queries"].clone())?
    } else {
        serde_json::from_str(if matches!(name, "grounded-qa" | "verified-qa") {
            QA
        } else {
            EVAL
        })?
    };
    let study = experiments::dataset(name)?;
    let (docs, queries) = if let Some(s) = &study {
        (
            s.docs.clone(),
            serde_json::from_value::<Vec<Query>>(s.cases.clone())?,
        )
    } else {
        (docs, queries)
    };
    let ground = queries
        .iter()
        .map(|q| (&q.relevant, &q.answer))
        .collect::<Vec<_>>();
    let path = dir.join("manifest.json");
    let mut m = json!({"start":Utc::now(),"status":"running","git_commit":git(&["rev-parse","HEAD"]),"dirty":git(&["status","--porcelain"]).map(|s|!s.is_empty()),"source_sha256":source_hash(),"executable_sha256":ir::hash(fs::read(std::env::current_exe()?)?),"lock_sha256":ir::hash(LOCK),"corpus_sha256":ir::hash(serde_json::to_vec(&docs)?),"queries_sha256":ir::hash(serde_json::to_vec(&queries)?),"labels_sha256":ir::hash(serde_json::to_vec(&ground)?),"plan":plan(name,weights.is_some()),"requested_model":model,"semantic_feature":ir::SEMANTIC});
    if verification::plan(name).is_some() {
        m["configuration_sha256"] = json!(ir::hash(serde_json::to_vec(c)?));
        m["agent_graph_sha256"] = json!(ir::hash(include_str!(
            "../../aether-execution/src/graph.rs"
        )));
        m["vectra_revision"] = json!("2b3eebde83d3f0c92749c63a2170ddc98d05f6bf");
    }
    if let Some(s) = &study {
        m["configuration_sha256"] = json!(ir::hash(serde_json::to_vec(c)?));
        m["workload_sha256"] = json!(ir::hash(serde_json::to_vec(&s.cases)?));
        m["vectra_revision"] = json!("2b3eebde83d3f0c92749c63a2170ddc98d05f6bf");
        write_json(&dir.join("cases.json"), &s.cases)?;
    }
    write_json(&path, &m)?;
    write_json(&dir.join("configuration.json"), c)?;
    write_json(&dir.join("queries.json"), &queries)?;
    write_json(
        &dir.join("environment.json"),
        &aether_telemetry::environment("see backend metadata for generation".into()),
    )?;
    let mut log = File::create_new(dir.join("requests.jsonl"))?;
    let result = guarded(c, || {
        ensure!(
            !multi || (model == "e5" && weights.is_some()),
            "multilingual requires --embedding-model e5 and --model-dir"
        );
        ensure!(
            verification::plan(name).is_none() || weights.is_none() || name == "verified-qa",
            "deterministic studies do not load models"
        );
        let init = Instant::now();
        let model = weights.map(|d| ir::load(d, model)).transpose()?;
        let p = model.as_deref();
        m["init_ns"] = json!(init.elapsed().as_nanos());
        m["embedding"] = json!(p.map(|x| x.metadata()));
        write_json(&path, &m)?;
        let mut trial = Trial {
            c,
            p,
            dir: &dir,
            log: log.try_clone()?,
            cancel,
        };
        if name == "retrieval-scaling" {
            return trial.scaling();
        }
        let root = dir.join("corpus");
        fs::create_dir_all(root.join("notes"))?;
        for (k, text) in &docs {
            ensure!(
                Path::new(k)
                    .components()
                    .all(|v| matches!(v, std::path::Component::Normal(_))),
                "invalid fixture"
            );
            fs::write(root.join(k), text)?
        }
        let db = dir.join("evaluation.sqlite");
        if name == "incremental" {
            return trial.incremental(&root, &db, &docs);
        }
        let build = trial.build(&root, &db, "initial")?;
        let idx = Index::open(&db, p)?;
        ensure!(
            docs.len() == idx.chunks.len()
                && queries
                    .iter()
                    .all(|q| q.relevant.iter().all(|s| docs.contains_key(s))),
            "dataset or chunk mismatch"
        );
        m["index"] = build;
        m["open_ns"] = json!(idx.open_ns);
        write_json(&path, &m)?;
        if name == "recovery" {
            return verification::run_study(&mut trial, name, &idx, &queries);
        }
        if let Some(s) = &study {
            return trial.study(name, &idx, &queries, &s.cases);
        }
        if verification::plan(name).is_some() {
            return verification::run_study(&mut trial, name, &idx, &queries);
        }
        if name == "grounded-qa" {
            trial.qa(&idx, &queries)
        } else {
            trial.quality(&idx, &queries)
        }
    });
    m["end"] = json!(Utc::now());
    match result {
        Ok((data, resources)) => {
            let summary = json!({"results":data,"resources":resources});
            write_json(&dir.join("summary.json"), &summary)?;
            fs::write(
                dir.join("summary.md"),
                format!(
                    "# {name}\n\nSampled peak process bytes {:?}. Timings in ns unless indicated. Percentiles below 100 samples are unstable.\n\n~~~json\n{}\n~~~\n",
                    resources.sampled_peak_aether_working_set_bytes,
                    serde_json::to_string_pretty(&data)?
                ),
            )?;
            m["status"] = json!("completed");
            write_json(&path, &m)?;
            Ok(dir)
        }
        Err(error) => {
            let detail = format!("{error:#}");
            line(&mut log, &json!({"error":detail}))?;
            m["status"] = json!("failed");
            m["error"] = json!(detail);
            write_json(&path, &m)?;
            Err(error)
        }
    }
}

impl Trial<'_> {
    fn qa(&mut self, idx: &Index, queries: &[Query]) -> Result<Value> {
        let c = self.c;
        ensure!(
            !c.execution.stream,
            "grounded comparison uses non-streaming generation"
        );
        let mut backend = RuntimeBackend::new(c)?;
        let meta =
            backend.discover_until(exec::deadline(c, Instant::now()), self.cancel.clone())?;
        ensure!(meta.model.digest.is_some(), "missing model digest");
        write_json(&self.dir.join("backend.json"), &meta)?;
        let mut arms = vec!["direct", "lexical", "oracle"];
        if self.p.is_some() {
            arms.insert(2, "hybrid")
        }
        let count = (arms.len() * queries.len() + 1) as u64;
        let mut engine = InferenceEngine::new(
            &mut backend,
            c,
            count,
            count * u64::from(c.inference.max_output_tokens),
        )?;
        journal(&mut engine, self.dir)?;
        let warm = exec::generate(
            c,
            &mut engine,
            "Return only OK.",
            exec::deadline(c, Instant::now()),
            self.cancel.clone(),
        )?;
        line(
            &mut self.log,
            &json!({"warmup":true,"diagnostics":warm.diagnostics}),
        )?;
        ensure!(warm.state == State::Completed, "warmup failed");
        let mut groups = BTreeMap::<&str, Vec<Value>>::new();
        for (i, q) in queries.iter().enumerate() {
            for j in 0..arms.len() {
                self.check()?;
                let arm = arms[(i + j) % arms.len()];
                let start = Instant::now();
                let end = exec::deadline(c, start);
                let l = Limits::default();
                let mut timing = Times::default();
                let hits = match arm {
                    "direct" => vec![],
                    "oracle" => idx
                        .chunks
                        .iter()
                        .enumerate()
                        .filter(|(_, ch)| q.relevant.contains(&ch.path))
                        .map(|(index, _)| Hit {
                            index,
                            rank: 1,
                            score: 1.,
                            components: [None, None, None],
                        })
                        .collect(),
                    _ => idx.rank(
                        if arm == "hybrid" {
                            Mode::Hybrid
                        } else {
                            Mode::Lexical
                        },
                        &q.text,
                        self.p,
                        &l,
                        &mut timing,
                    )?,
                };
                let mut ev = idx.select(&hits, &l)?;
                idx.verify(&ev)?;
                let allowed = (c
                    .inference
                    .context_length
                    .saturating_sub(c.inference.max_output_tokens)
                    .saturating_sub(128) as usize)
                    .min(c.graph.max_input_bytes);
                ir::fit(&q.text, &mut ev, allowed);
                let prompt = if arm == "direct" {
                    format!(
                        "Return just the short factual answer. If unsupported reply UNKNOWN.\nQuestion: {}",
                        q.text
                    )
                } else {
                    ir::prompt(&q.text, &ev)
                };
                ensure!(prompt.len() <= allowed, "context budget exceeded");
                let retrieval_ns = start.elapsed().as_nanos();
                let found = ev.iter().any(|e| q.relevant.contains(&e.chunk.path));
                let generation = Instant::now();
                let g = if ev.is_empty() && arm != "direct" {
                    None
                } else {
                    Some(exec::generate(
                        c,
                        &mut engine,
                        &prompt,
                        end,
                        self.cancel.clone(),
                    )?)
                };
                let generation_ns = generation.elapsed().as_nanos();
                let response = g
                    .as_ref()
                    .and_then(|g| g.text.as_deref())
                    .unwrap_or(if g.is_none() { "UNKNOWN" } else { "" });
                let complete = g.as_ref().is_none_or(|g| g.state == State::Completed);
                let citations = ir::citations(response, &ev);
                let supported = citations.cited.iter().any(|s| {
                    ev.iter()
                        .any(|e| &e.citation == s && q.relevant.contains(&e.chunk.path))
                });
                let mut answer = response.trim().to_owned();
                for label in &citations.cited {
                    answer = answer.replace(label, "")
                }
                let abstained = complete && response.trim() == "UNKNOWN";
                let answerable = !q.relevant.is_empty();
                let correct = complete
                    && answer.trim() == q.answer.as_deref().context("missing expected answer")?;
                let row = json!({"query":i,"arm":arm,"found":found,"evidence":ev,"answerable":answerable,"correct":correct,"response":response,"abstained":abstained,"unsupported":!abstained&&!correct,"cites_relevant":supported,"citations":citations,"retrieval_ns":retrieval_ns,"generation_ns":generation_ns,"total_ns":start.elapsed().as_nanos(),"timing":timing,"generated_tokens":g.as_ref().and_then(|g|g.tokens),"inference":g.as_ref().map(|g|&g.diagnostics),"resources":g.as_ref().map(|g|&g.resources)});
                line(&mut self.log, &row)?;
                ensure!(
                    g.as_ref()
                        .is_none_or(|g| matches!(g.state, State::Completed | State::Truncated)),
                    "generation failed"
                );
                groups.entry(arm).or_default().push(row);
            }
        }
        let mut summary = json!({});
        for (arm, rows) in groups {
            let n = |pred: fn(&Value) -> bool| rows.iter().filter(|r| pred(r)).count();
            let sum = |key: &str| rows.iter().map(|r| r[key].as_u64().unwrap()).sum::<u64>();
            let tokens = |key: &str| {
                rows.iter()
                    .filter(|r| !r["inference"].is_null())
                    .map(|r| r["inference"]["timings"][key].as_u64())
                    .sum::<Option<u64>>()
            };
            summary[arm] = json!({"n":rows.len(),"answerable":n(|r|r["answerable"]==true),"correct":n(|r|r["correct"]==true),"factual":n(|r|r["answerable"]==true&&r["correct"]==true),"retrieved":n(|r|r["found"]==true),"wrong_despite_hit":n(|r|r["found"]==true&&r["correct"]==false),"correct_abstention":n(|r|r["answerable"]==false&&r["abstained"]==true),"incorrect_abstention":n(|r|r["answerable"]==true&&r["abstained"]==true),"unsupported":n(|r|r["unsupported"]==true),"with_citation":n(|r|r["citations"]["covered"]==true),"invalid_citation":n(|r|r["citations"]["valid"]==false),"cites_relevant":n(|r|r["cites_relevant"]==true),"calls":n(|r|!r["inference"].is_null()),"tokens":tokens("eval_count"),"prompt_tokens":tokens("prompt_eval_count"),"total_ns":sum("total_ns"),"generation_ns":sum("generation_ns"),"retrieval_ns":sum("retrieval_ns")});
        }
        Ok(summary)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn metrics() {
        let paths = ["x", "a", "b"].map(String::from);
        let expected = ["a", "b"].map(String::from);
        let v = score(&paths, &expected).unwrap();
        assert_eq!(v["r1"], 0.);
        assert_eq!(v["r3"], 1.);
        assert_eq!(v["r5"], 1.);
        assert_eq!(v["p5"], 0.4);
        assert_eq!(v["mrr"], 0.5);
        assert!((v["ndcg5"].as_f64().unwrap() - 0.6934264).abs() < 1e-6);
        assert!(score(&paths, &[]).is_none());
    }
    #[test]
    fn separate_labels() {
        let q: Vec<Query> = serde_json::from_str(EVAL).unwrap();
        let dev: Vec<Query> = serde_json::from_str(include_str!(
            "../../../fixtures/retrieval/v1/development.json"
        ))
        .unwrap();
        assert!(
            q.len() >= 60
                && q.iter().all(|x| dev.iter().all(
                    |y| x.text != y.text && x.relevant.iter().all(|p| !y.relevant.contains(p))
                ))
        );
        assert_eq!(
            q.iter().map(|x| &x.category).collect::<HashSet<_>>().len(),
            6
        );
    }
}
