//! Fixed, synthetic context and retention studies.
use super::*;
use ir::{
    context::{Budget, Options, Order, Policy, Template},
    memory::{Entry, Kind, Reference, Scope, Status, Store},
};
const SELECTION: &str = include_str!("../../../fixtures/context/v1/selection.json");
const CONTROLLED: &str = include_str!("../../../fixtures/context/v1/controlled.json");
pub(super) struct Study {
    pub docs: BTreeMap<String, String>,
    pub cases: Value,
}
fn arms(name: &str) -> &'static [&'static str] {
    match name {
        "context-selection" => &[
            "legacy", "one", "three", "five", "cost", "mmr", "knapsack", "adaptive",
        ],
        "optimizer-qa" => &["legacy", "one", "three", "adaptive"],
        "context-width" => &["one", "two", "three", "five", "oracle"],
        "distractors" => &["one", "two", "three", "five"],
        "evidence-order" => &["first", "middle", "last", "shuffle"],
        "prompt-compactness" => &["historical", "compact"],
        "selective-memory" => &["disabled", "enabled"],
        _ => &[],
    }
}
fn answerable(q: &Query) -> bool {
    q.answer
        .as_deref()
        .is_some_and(|answer| answer != "UNKNOWN")
}
fn generating(name: &str) -> bool {
    !matches!(name, "context-selection" | "selective-memory")
}
pub(super) fn plan(name: &str, dense: bool) -> Option<Value> {
    let n = match name {
        "context-selection" => 80,
        "optimizer-qa" => 16,
        "context-width" | "prompt-compactness" => 15,
        "distractors" | "evidence-order" => 12,
        "selective-memory" => 6,
        _ => return None,
    };
    let calls = if generating(name) {
        n * arms(name).len()
    } else {
        0
    };
    Some(
        json!({"experiment":name,"semantic":dense,"feature":ir::SEMANTIC,"cases":n,"arms":arms(name),"max_calls_excluding_warmup":calls,"warmup":usize::from(calls>0),"order":"rotate by question","parameters":Options::default(),"limits":Limits::default(),"seed":42}),
    )
}
pub(super) fn dataset(name: &str) -> Result<Option<Study>> {
    let (docs, cases) = match name {
        "recovery" => {
            let v: Value =
                serde_json::from_str(include_str!("../../../fixtures/verification/recovery.json"))?;
            (
                serde_json::from_value(v["corpus"].clone())?,
                v["queries"].clone(),
            )
        }
        "context-selection" | "optimizer-qa" => {
            let d: Value = serde_json::from_str(SELECTION)?;
            let mut cases = d["queries"].clone();
            if name == "optimizer-qa" {
                cases = json!(
                    cases
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter(|q| q["split"] == "held-out")
                        .take(16)
                        .collect::<Vec<_>>()
                )
            }
            (serde_json::from_value(d["corpus"].clone())?, cases)
        }
        "distractors" | "evidence-order" => {
            let cases: Value = serde_json::from_str(CONTROLLED)?;
            let mut docs = BTreeMap::new();
            for q in cases.as_array().unwrap() {
                docs.extend(serde_json::from_value::<BTreeMap<String, String>>(
                    q["pool"].clone(),
                )?)
            }
            (docs, cases)
        }
        "context-width" | "prompt-compactness" => {
            (serde_json::from_str(CORPUS)?, serde_json::from_str(QA)?)
        }
        "selective-memory" => (
            BTreeMap::from([("test.txt".into(), "source marker Azurite".into())]),
            json!(
                ["language", "color", "source", "expired", "other", "missing"].map(
                    |text| json!({"text":text,"category":"memory","relevant":[],"answer":null})
                )
            ),
        ),
        _ => return Ok(None),
    };
    Ok(Some(Study { docs, cases }))
}
fn supplied(idx: &Index, paths: &[String]) -> Result<Vec<Hit>> {
    paths
        .iter()
        .enumerate()
        .map(|(i, p)| {
            Ok(Hit {
                index: idx
                    .chunks
                    .iter()
                    .position(|x| &x.path == p)
                    .context("unknown controlled source")?,
                rank: i + 1,
                score: 1. / (i + 1) as f64,
                components: [None, None, None],
            })
        })
        .collect()
}
fn fraction(a: usize, b: usize) -> Option<f64> {
    (b > 0).then(|| a as f64 / b as f64)
}
fn budget(c: &Config) -> Budget {
    Budget {
        capacity: c.inference.context_length as usize,
        reserve: c.inference.max_output_tokens as usize,
        max_bytes: c.graph.max_input_bytes,
    }
}
fn settings(arm: &str, limited: bool) -> (Options, Limits) {
    let policy = match arm {
        "legacy" => Policy::Legacy,
        "cost" => Policy::Cost,
        "mmr" => Policy::Mmr,
        "knapsack" => Policy::Knapsack,
        "adaptive" => Policy::Adaptive,
        _ => Policy::TopK,
    };
    let mut o = Options {
        policy,
        ..Default::default()
    };
    let top_k = match arm {
        "one" => 1,
        "two" => 2,
        "three" => 3,
        _ => 5,
    };
    let mut l = Limits {
        top_k,
        ..Default::default()
    };
    if limited {
        l.evidence_bytes = 160
    }
    if arm == "compact" {
        o.template = Template::CompactV1
    }
    if arm == "shuffle" {
        o.order = Order::Shuffle
    }
    (o, l)
}
fn digest<T: Serialize>(x: T) -> Result<String> {
    Ok(ir::hash(serde_json::to_vec(&x)?))
}
impl Trial<'_> {
    pub(super) fn study(
        &mut self,
        name: &str,
        idx: &Index,
        queries: &[Query],
        cases: &Value,
    ) -> Result<Value> {
        if name == "selective-memory" {
            return self.memory_study(idx, queries);
        }
        let c = self.c;
        let generate = generating(name);
        let mut backend = generate.then(|| RuntimeBackend::new(c)).transpose()?;
        if let Some(backend) = &mut backend {
            ensure!(!c.execution.stream, "use non-streaming generation");
            let meta =
                backend.discover_until(exec::deadline(c, Instant::now()), self.cancel.clone())?;
            write_json(&self.dir.join("backend.json"), &meta)?;
            ensure!(meta.model.digest.is_some(), "missing model digest");
            if matches!(name, "context-width" | "prompt-compactness") {
                ensure!(
                    meta.model.digest.as_deref() == Some(crate::historical_digest(c))
                        && c.inference.max_output_tokens == 48
                        && c.inference.temperature == 0.
                        && c.inference.seed == 42
                        && c.inference.context_length == 2048,
                    "historical settings required, use llama3.2:3b and --max-tokens 48"
                );
            }
        }
        let methods = arms(name);
        let count = (queries.len() * methods.len() + 1) as u64;
        let mut engine = backend
            .as_mut()
            .map(|b| {
                InferenceEngine::new(
                    b,
                    c,
                    count,
                    count * u64::from(c.inference.max_output_tokens),
                )
            })
            .transpose()?;
        if let Some(engine) = &mut engine {
            journal(engine, self.dir)?;
            let warm = exec::generate(
                c,
                engine,
                "Return only OK.",
                exec::deadline(c, Instant::now()),
                self.cancel.clone(),
            )?;
            line(
                &mut self.log,
                &json!({"warmup":true,"diagnostics":warm.diagnostics,"resources":warm.resources}),
            )?;
            ensure!(warm.state == State::Completed, "warmup failed");
        }
        let mut groups = BTreeMap::<String, Vec<Value>>::new();
        for (i, q) in queries.iter().enumerate() {
            self.check()?;
            let case = &cases[i];
            let controlled = case.get("order").is_some();
            let mut times = Times::default();
            let rank_start = Instant::now();
            let fixed = if controlled {
                supplied(
                    idx,
                    &serde_json::from_value::<Vec<String>>(case["order"].clone())?,
                )?
            } else {
                idx.rank(
                    if self.p.is_some() {
                        Mode::Hybrid
                    } else {
                        Mode::Lexical
                    },
                    &q.text,
                    self.p,
                    &Limits::default(),
                    &mut times,
                )?
            };
            let rank_ns = rank_start.elapsed().as_nanos();
            let candidate_hash = digest(&fixed)?;
            line(
                &mut self.log,
                &json!({"ranking":i,"candidate_sha256":candidate_hash,"candidates":fixed,"timing":times,"rank_ns":rank_ns,"controlled":controlled}),
            )?;
            for j in 0..methods.len() {
                self.check()?;
                let arm = methods[(i + j) % methods.len()];
                let mut hits = if arm == "oracle" {
                    supplied(idx, &q.relevant)?
                } else {
                    fixed.clone()
                };
                if matches!(arm, "middle" | "last") {
                    let h = hits.remove(0);
                    hits.insert(if arm == "middle" { 2 } else { 4 }, h);
                    for (j, h) in hits.iter_mut().enumerate() {
                        h.rank = j + 1
                    }
                }
                let (opt, l) = settings(arm, q.category == "limited");
                let start = Instant::now();
                let s = idx.optimize(&hits, &q.text, &l, budget(c), &opt, Default::default())?;
                let processing = Instant::now();
                let g = if generate && !s.report.abstain {
                    Some(exec::generate(
                        c,
                        engine.as_mut().context("missing generation engine")?,
                        &s.prompt,
                        exec::deadline(c, start),
                        self.cancel.clone(),
                    )?)
                } else {
                    None
                };
                let generation_ns = processing.elapsed().as_nanos();
                let wall = start.elapsed().as_nanos();
                let paths = s
                    .documents
                    .iter()
                    .map(|e| e.chunk.path.as_str())
                    .collect::<Vec<_>>();
                let canon = |p: &str| {
                    case.get("equivalent")
                        .and_then(|v| v.get(p))
                        .and_then(Value::as_str)
                        .unwrap_or(p)
                        .to_owned()
                };
                let selected = paths.iter().map(|x| canon(x)).collect::<HashSet<_>>();
                let n = q.relevant.iter().filter(|x| selected.contains(*x)).count();
                let required = q.relevant.len();
                let complete = g.as_ref().is_none_or(|x| x.state == State::Completed);
                let response = g
                    .as_ref()
                    .and_then(|x| x.text.as_deref())
                    .unwrap_or(if s.report.abstain { "UNKNOWN" } else { "" });
                let refs = ir::citations(response, &s.documents);
                let mut answer = response.trim().to_owned();
                for id in &refs.cited {
                    answer = answer.replace(id, "")
                }
                let bare = complete && response.trim() == "UNKNOWN";
                let strict = complete && Some(answer.trim()) == q.answer.as_deref();
                let cited = s
                    .documents
                    .iter()
                    .filter(|e| {
                        refs.cited.contains(&e.citation)
                            && q.relevant.contains(&canon(&e.chunk.path))
                    })
                    .count();
                let support = answerable(q);
                let alt = case
                    .get("alternative")
                    .and_then(Value::as_str)
                    .is_some_and(|v| answer.trim() == v);
                let mut row = json!({"arm":arm,"query":i,"split":case["split"],"category":q.category,"candidate_sha256":candidate_hash,"context_sha256":digest(&paths)?,"prompt_sha256":ir::hash(&s.prompt),"paths":paths,"limits":l,"report":s.report,"required":required,"answerable":support,"hits":n,"recall":fraction(n,required),"precision":fraction(n,paths.len()),"complete":(required>0).then_some(n==required),"redundant":paths.len()-selected.len(),"utilization":fraction(s.report.cost.prompt_bytes-(budget(c).allowance()?-s.report.cost.available),s.report.cost.available),"wall_ns":wall,"rank_ns":rank_ns,"calls":usize::from(g.is_some())});
                if generate {
                    let scored = json!({"response":response,"correct":strict,"factual":support.then_some(strict),"bare":bare,"model_unknown":g.is_some()&&bare,"deterministic_abstention":s.report.abstain,"cited_support":cited,"citations":refs,"wrong_number":!strict&&answer.trim().parse::<u64>().is_ok(),"distractor_value":alt||paths.iter().any(|p|case["values"][*p].as_str()==Some(answer.trim())),"wrong_entity":paths.iter().any(|p|(p.contains("lexical")||p.contains("identifier")||p.contains("semantic"))&&case["values"][*p].as_str()==Some(answer.trim())),"inference":g.as_ref().map(|v|&v.diagnostics),"resources":g.as_ref().map(|v|&v.resources),"generation_ns":g.as_ref().map(|_|generation_ns),"tokens":g.as_ref().and_then(|v|v.tokens)});
                    row.as_object_mut()
                        .unwrap()
                        .extend(scored.as_object().unwrap().clone());
                }
                line(&mut self.log, &row)?;
                ensure!(
                    g.as_ref()
                        .is_none_or(|v| matches!(v.state, State::Completed | State::Truncated)),
                    "generation failed"
                );
                let group = if name == "context-selection" {
                    format!("{}/{arm}", case["split"].as_str().unwrap())
                } else {
                    arm.into()
                };
                groups.entry(group).or_default().push(row);
            }
        }
        let mut results = json!({});
        for (arm, g) in groups {
            let sum = |field: &str| g.iter().filter(|v| v[field] == true).count();
            let mean = |f: fn(&Value) -> &Value| {
                let v = g.iter().filter_map(|x| f(x).as_f64()).collect::<Vec<_>>();
                (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
            };
            let count = g.iter().filter(|x| x["required"] != 0).count();
            let mut v = json!({"n":g.len(),"positive":count,"coverage":fraction(sum("complete"),count),"recall":mean(|x|&x["recall"]),"precision":mean(|x|&x["precision"]),"passages":mean(|x|&x["report"]["supplied"]),"evidence_bytes":mean(|x|&x["report"]["cost"]["evidence"]),"prompt_bytes":mean(|x|&x["report"]["cost"]["prompt_bytes"]),"optimization_ns":describe(g.iter().map(|x|x["report"]["total_ns"].as_f64().unwrap()).collect()),"dp_bytes_max":g.iter().map(|x|x["report"]["dp_bytes"].as_u64().unwrap()).max(),"redundant":mean(|x|&x["redundant"]),"utilization":mean(|x|&x["utilization"]),"calls":g.iter().filter(|x|x["calls"]==1).count(),"wall_ns":g.iter().map(|v|v["wall_ns"].as_u64().unwrap()).sum::<u64>()});
            if generate {
                let totals = |key: &str| {
                    g.iter()
                        .filter(|x| x["calls"] == 1)
                        .map(|x| x["inference"]["timings"][key].as_u64())
                        .sum::<Option<u64>>()
                };
                v["qa"] = json!({"correct":sum("correct"),"facts":sum("factual"),"bare":sum("bare"),"wrong_number":sum("wrong_number"),"wrong_entity":sum("wrong_entity"),"correct_abstentions":g.iter().filter(|x|x["answerable"]==false&&x["bare"]==true).count(),"incorrect_abstentions":g.iter().filter(|x|x["answerable"]==true&&x["bare"]==true).count(),"invalid":g.iter().filter(|x|x["citations"]["valid"]==false).count(),"with_relevant_citation":g.iter().filter(|x|x["cited_support"]!=0).count(),"prompt_tokens":totals("prompt_eval_count"),"generated":totals("eval_count"),"prompt_ns":totals("prompt_eval_duration_ns"),"generation_ns":g.iter().filter_map(|x|x["generation_ns"].as_u64()).sum::<u64>()});
            }
            results[arm] = v
        }
        Ok(results)
    }
}

impl Trial<'_> {
    fn memory_study(&mut self, idx: &Index, queries: &[Query]) -> Result<Value> {
        let path = self.dir.join("test-memory.sqlite");
        let mut db = Store::open(&path)?;
        let project = Scope::Project("demo".into());
        let corpus = Scope::Corpus("evaluation".into());
        let entry = |key: &str, value: &str| Entry {
            scope: project.clone(),
            key: key.into(),
            value: value.into(),
            kind: Kind::Fact,
            source: None,
            expires: None,
            replaces: None,
        };
        let pref = db.save(Entry {
            kind: Kind::Preference,
            ..entry("language", "Rust")
        })?;
        ensure!(db.save(entry("copy", "Rust")).is_err(), "duplicate");
        let old = db.save(entry("color", "red"))?;
        ensure!(db.save(entry("color", "blue")).is_err(), "conflict");
        let current = db.save(Entry {
            replaces: Some(old.id),
            ..entry("color", "blue")
        })?;
        let expired = db.save(entry("expired", "expired datum"))?;
        db.expire(expired.id)?;
        db.save(Entry {
            scope: Scope::Project("isolated".into()),
            ..entry("other", "isolated")
        })?;
        let ch = &idx.chunks[0];
        let reference = db.save(Entry {
            kind: Kind::Reference,
            scope: corpus.clone(),
            source: Some(Reference::new(idx, ch)),
            ..entry("source", &ch.text)
        })?;
        ensure!(
            db.lookup(&corpus, None, "source")?.records().is_empty(),
            "unverified reference"
        );
        drop(db);
        let mut db = Store::open(&path)?;
        let snapshot = digest(db.validate(None, Some(idx))?)?;
        let mut results = json!({});
        for enabled in [false, true] {
            let mut correct = 0;
            let mut found = 0;
            let mut costs = 0;
            let mut wall = 0;
            for (i, q) in queries.iter().enumerate() {
                self.check()?;
                let scope = if i == 2 { &corpus } else { &project };
                let expected = [pref.id, current.id, reference.id].get(i).copied();
                let start = Instant::now();
                let mem = if enabled {
                    db.lookup(scope, Some(idx), &q.text)?
                } else {
                    Default::default()
                };
                let s = idx.optimize(
                    &[],
                    &q.text,
                    &Limits::default(),
                    budget(self.c),
                    &Options::default(),
                    mem,
                )?;
                let elapsed = start.elapsed().as_nanos();
                let ids = s
                    .references
                    .iter()
                    .map(|x| x["id"].as_i64().unwrap())
                    .collect::<Vec<_>>();
                found += ids.len();
                correct += usize::from(expected.is_some_and(|id| ids.contains(&id)));
                wall += elapsed;
                costs += s.report.cost.memory;
                line(
                    &mut self.log,
                    &json!({"query":i,"enabled":enabled,"scope":scope,"expected":expected,"supplied":ids,"report":s.report,"calls":0,"elapsed_ns":elapsed,"snapshot_sha256":snapshot}),
                )?;
                ensure!(ids.iter().all(|id| Some(*id) == expected), "contamination");
            }
            results[if enabled { "enabled" } else { "disabled" }] = json!({"precision":fraction(correct,found),"recall":fraction(correct,3),"contamination":fraction(found-correct,found),"correct":correct,"supplied":found,"calls":0,"wall_ns":wall,"memory_bytes":costs});
        }
        db.forget(current.id)?;
        ensure!(
            db.lookup(&project, None, "color")?.records().is_empty(),
            "forgotten record resurfaced"
        );
        let root = self.dir.join("corpus");
        let file = root.join("test.txt");
        let index = self.dir.join("evaluation.sqlite");
        fs::write(&file, "changed source marker Quartz")?;
        self.build(&root, &index, "change")?;
        let changed = Index::open(&index, self.p)?;
        ensure!(
            db.lookup(&corpus, Some(&changed), "source")?
                .records()
                .is_empty()
                && db.validate(Some(&corpus), Some(&changed))?[0].status == Status::Stale,
            "stale record"
        );
        let new = &changed.chunks[0];
        db.save(Entry {
            kind: Kind::Reference,
            scope: corpus.clone(),
            source: Some(Reference::new(&changed, new)),
            replaces: Some(reference.id),
            ..entry("source", &new.text)
        })?;
        fs::remove_file(file)?;
        self.build(&root, &index, "delete")?;
        let deleted = Index::open(&index, self.p)?;
        ensure!(
            db.lookup(&corpus, Some(&deleted), "source")?
                .records()
                .is_empty()
                && db
                    .validate(Some(&corpus), Some(&deleted))?
                    .iter()
                    .any(|r| r.status == Status::Invalid),
            "deleted source"
        );
        results["lifecycle"] = json!({"duplicate_rejected":true,"conflict_rejected":true,"expired_excluded":true,"forgotten":true,"stale_excluded":true,"deleted_excluded":true,"snapshot_sha256":snapshot});
        Ok(results)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frozen_workloads() -> Result<()> {
        let d = dataset("context-selection")?.unwrap();
        let groups = |split: &str| {
            d.cases
                .as_array()
                .unwrap()
                .iter()
                .filter(|q| q["split"] == split)
                .map(|q| q["family"].as_str().unwrap())
                .collect::<HashSet<_>>()
        };
        assert!(groups("held-out").is_disjoint(&groups("development")));
        assert_eq!(groups("held-out").len(), 8);
        assert_eq!(fraction(0, 0), None);
        let cases = dataset("distractors")?.unwrap();
        let cases: Vec<Query> = serde_json::from_value(cases.cases)?;
        assert!(cases.iter().all(answerable));
        assert!(cases.iter().any(|q| q.category == "conflict"));
        assert!(!answerable(&Query {
            text: "no evidence".into(),
            category: "unsupported".into(),
            relevant: vec![],
            answer: Some("UNKNOWN".into())
        }));
        assert_eq!(arms("optimizer-qa").len(), 4);
        assert_eq!(fraction(2, 4), Some(0.5));
        let a = dataset("distractors")?.unwrap();
        let b = dataset("evidence-order")?.unwrap();
        assert_eq!(digest(&a.cases)?, digest(&b.cases)?);
        for x in a.cases.as_array().unwrap() {
            let paths = x["order"].as_array().unwrap();
            assert_eq!(paths.len(), 5);
            assert_eq!(paths[0], x["relevant"][0]);
            assert_eq!(paths.iter().collect::<HashSet<_>>().len(), 5);
        }
        Ok(())
    }
}
