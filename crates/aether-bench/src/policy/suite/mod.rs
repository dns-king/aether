//! Matched studies, sharing the production selectors and the original policy fixtures.
use super::*;
use aether_execution as exec;
use aether_execution::verification as verify;
use ir::context;
use std::{collections::BTreeSet, time::Duration};
mod evidence;
mod fixtures;
mod journal;
mod live;
mod offline;
mod stats;
#[cfg(test)]
mod tests;
pub use journal::{audit, compare, report};

pub struct Spec<'a> {
    pub profile: &'a str,
    pub only: Option<&'a str>,
    pub artifact: Option<&'a Path>,
    pub dataset: Option<&'a Path>,
    pub weights: Option<&'a Path>,
    pub embedding: &'a str,
    pub ollama: bool,
}
pub fn list() -> Value {
    json!({"profiles":["smoke","offline","controlled","full"],"offline":["routing","verification","retrieval","test","shift","fresh"],"controlled":["qa","selective","prefix","backend"],"optional_assets":["--dataset and --artifact","--model-dir and --embedding-model","AETHER_NATIVE_MODEL_PATH","--with-ollama"]})
}
#[derive(Serialize, Deserialize, Clone, Debug)]
struct Job {
    name: String,
    dataset: String,
    queries: Vec<String>,
    conditions: Vec<String>,
    repetitions: usize,
    warmups: usize,
    max_calls: usize,
    max_tokens: usize,
    requirements: String,
    skip: Option<String>,
    primary: String,
}
fn design(c: &Config, s: &Spec<'_>) -> Result<Vec<Job>> {
    let smoke = s.profile == "smoke";
    let mut jobs = vec![];
    for name in [
        "routing",
        "verification",
        "retrieval",
        "test",
        "shift",
        "fresh",
        "qa",
        "selective",
        "prefix",
        "backend",
    ] {
        let live = matches!(name, "qa" | "selective" | "prefix" | "backend");
        if s.only.is_some_and(|v| name != v)
            || !match s.profile {
                "smoke" => matches!(name, "routing" | "verification" | "retrieval" | "fresh"),
                "offline" => !live,
                "controlled" => live,
                "full" => true,
                _ => false,
            }
        {
            continue;
        }
        let mut j = Job {
            name: name.into(),
            dataset: String::new(),
            queries: vec![],
            conditions: vec![],
            repetitions: if live || smoke { 1 } else { 5 },
            warmups: usize::from(live),
            max_calls: 0,
            max_tokens: 0,
            requirements: String::new(),
            skip: None,
            primary: "quality".into(),
        };
        let mut arms = vec![];
        let mut need = vec![];
        if live {
            j.requirements = "native-llama, local llama3.2:3b GGUF, reject memory".into();
            if !aether_inference::NATIVE {
                need.push("native-llama disabled")
            }
            if !Path::new(&c.native.model_path).is_file() {
                need.push("missing explicit native model")
            }
        }
        if matches!(name, "qa" | "test" | "shift" | "fresh") && !smoke {
            j.requirements
                .push_str(" frozen lexical ridge and original policy dataset");
            if !s.artifact.is_some_and(Path::is_file) {
                need.push("missing --artifact")
            }
            if !s.dataset.is_some_and(|d| d.join("dataset.json").is_file()) {
                need.push("missing --dataset")
            }
        }
        match name {
            "routing" | "verification" => {
                let text = if name == "routing" {
                    fixtures::ROUTES
                } else {
                    fixtures::CHECKS
                };
                let mut rows: Vec<Value> = serde_json::from_str(text)?;
                if smoke {
                    rows.truncate(6)
                }
                j.dataset = fingerprint(&rows);
                j.queries = rows.iter().map(fingerprint).collect();
                arms.push(if name == "routing" {
                    "router"
                } else {
                    "verify"
                });
            }
            "prefix" | "backend" => {
                let cases = crate::native::cases(if name == "prefix" {
                    "native-cache"
                } else {
                    "backend-comparison"
                });
                j.dataset = fingerprint(&cases);
                j.queries = cases.iter().map(fingerprint).collect();
                if name == "backend" {
                    arms.extend(["native", "ollama"]);
                    j.requirements
                        .push_str(", explicit --with-ollama and matching local model");
                    if !s.ollama {
                        need.push("Ollama comparison not requested")
                    }
                } else {
                    arms.extend(["off", "on"]);
                    j.repetitions = 2;
                }
                j.warmups = 2;
                j.max_calls = 2 * cases.len() * j.repetitions + j.warmups;
                j.max_tokens =
                    2 * cases.iter().map(|q| q.2 as usize).sum::<usize>() * j.repetitions + 16;
            }
            "selective" => {
                let tasks = fixtures::tasks()?;
                j.dataset = fingerprint(&tasks);
                j.queries = tasks.iter().map(fingerprint).collect();
                arms.extend(["direct", "selective", "direct16"]);
                j.max_calls = 1 + tasks.len() * 3;
                j.max_tokens = 8
                    + 16 * tasks.len()
                    + tasks.iter().map(|q| q.max_tokens as usize).sum::<usize>() * 2;
            }
            "qa" => {
                let q = fixtures::qa()?;
                j.dataset = fingerprint(&(fixtures::corpus("test")?.0, &q));
                j.queries = q.iter().map(fingerprint).collect();
                arms.extend(["mmr", "learned", "gold"]);
                j.max_calls = 55;
                j.max_tokens = 2640;
            }
            _ => {
                let set = if smoke {
                    "smoke"
                } else if name == "retrieval" {
                    "fresh"
                } else {
                    name
                };
                let data = fixtures::corpus(set)?;
                j.dataset = fingerprint(&data);
                j.queries = data.1.iter().map(fingerprint).collect();
                if name == "retrieval" {
                    arms.push("lexical");
                    j.requirements =
                        "dense/hybrid require semantic-search and explicit local embedding weights"
                            .into();
                    if ir::SEMANTIC && s.weights.is_some_and(Path::is_dir) && !smoke {
                        arms.extend(["dense", "hybrid"])
                    }
                } else {
                    arms.extend([
                        "Legacy", "Top1", "Top3", "Top5", "Cost", "Mmr", "Knapsack", "Adaptive",
                        "Oracle", "Rule", "Random", "depth10", "count3", "minus128", "plus128",
                    ]);
                    if name == "fresh" && !need.is_empty() {
                        j.requirements = format!("policy conditions skipped: {}", need.join(", "));
                        need.clear()
                    } else if !smoke {
                        arms.extend(["BestFixed", "Proposed", "Learned"])
                    }
                }
            }
        }
        j.conditions = arms.into_iter().map(String::from).collect();
        if !need.is_empty() {
            j.skip = Some(need.join(", "))
        }
        j.primary = match name {
            "routing" => "intent and allowed route agreement",
            "verification" => "expected terminal outcome",
            "retrieval" => "MRR@10",
            "qa" | "selective" => "strict correctness",
            "prefix" | "backend" => "strict correctness where labelled, latency and token cost",
            _ => "evidence utility and complete-set coverage",
        }
        .into();
        jobs.push(j)
    }
    ensure!(!jobs.is_empty(), "no matching experiments in profile");
    Ok(jobs)
}
struct Session<'a> {
    c: &'a Config,
    spec: Spec<'a>,
    dir: PathBuf,
    cancel: &'a Cancellation,
    end: Instant,
    log: File,
    sequence: usize,
    meta: Value,
}
impl Session<'_> {
    fn check(&self) -> Result<()> {
        ensure!(!self.cancel.requested(), "cancelled");
        ensure!(Instant::now() < self.end, "session expired");
        Ok(())
    }
    #[allow(clippy::too_many_arguments)]
    fn emit(
        &mut self,
        j: &Job,
        i: usize,
        arm: &str,
        group: &str,
        family: &str,
        metrics: Value,
        detail: Value,
    ) -> Result<()> {
        let id = fingerprint(&(&j.name, &j.dataset, &j.queries[i], arm));
        let r = json!({"id":id,"order":self.sequence,"experiment":j.name,"query":j.queries[i],"index":i,"condition":arm,"group":group,"family":family,"metrics":metrics,"detail":detail});
        line(&mut self.log, &r)?;
        self.sequence += 1;
        Ok(())
    }
    fn frozen(&self) -> Result<(Artifact, usize)> {
        let d = self.spec.dataset.context("dataset")?;
        let a = Artifact::load(
            self.spec.artifact.context("artifact")?,
            &ir::policy::identity(),
        )?;
        let train = data::load(d, "train")?;
        ensure!(
            data::digest(&train)? == a.train
                && data::digest(&data::load(d, "validation")?)? == a.validation,
            "incompatible training split"
        );
        Ok((a, evaluate::best(&train, DEFAULT)))
    }
}
pub fn run(c: &Config, s: Spec<'_>, dry: bool, cancel: &Cancellation) -> Result<Value> {
    let jobs = design(c, &s)?;
    let id = format!("suite-{}-{}", s.profile, uuid::Uuid::new_v4());
    let dir = c.benchmark.output_directory.join(&id);
    let seconds = c.execution.session_seconds.unwrap_or(1800).min(1800);
    let calls: usize = jobs.iter().map(|j| j.max_calls).sum();
    let tokens: usize = jobs.iter().map(|j| j.max_tokens).sum();
    let mut cfg = c.clone();
    cfg.execution.memory_policy = aether_core::Policy::Reject;
    let mut plan = json!({"schema":1,"id":id,"profile":s.profile,"directory":dir,"jobs":jobs,"max_calls":calls,"max_tokens":tokens,"seconds":seconds,"memory":"disabled","admission":cfg.execution,"runtime":cfg.runtime,"graph":cfg.graph,"seed":42,"bootstrap":[827,10000],"selector":ir::policy::identity(),"embedding":s.embedding,"semantic":ir::SEMANTIC,"native":aether_inference::NATIVE,"model":c.inference.model,"sampling":{"temperature":0,"context":2048,"threads":4,"batch_threads":8,"backend_comparison_batch_threads":4,"batch":256,"micro_batch":128,"output":"QA 48, selective fixture caps and direct16, native case caps"},"context":{"depth":20,"top_k":5,"reserve":48,"grid":["depth10","count3","minus128","plus128"]},"reward":DEFAULT,"order":"rotate by query and round, reverse QA blocks, separate backend residency","warmup":"live unscored per block, first retrieval pass separate"});
    for (v, j) in plan["jobs"].as_array_mut().unwrap().iter_mut().zip(&jobs) {
        v["query_count"] = json!(j.queries.len());
        if j.name == "retrieval" && j.conditions.len() == 1 {
            v["skipped_modes"] = json!(if !ir::SEMANTIC {
                "dense/hybrid: semantic-search disabled"
            } else if s.profile == "smoke" {
                "dense/hybrid: smoke is lexical only"
            } else {
                "dense/hybrid: missing --model-dir"
            })
        }
    }
    if dry {
        return Ok(plan);
    }
    ensure!(
        !cfg!(debug_assertions),
        "suite measurements require release"
    );
    ensure!(
        c.execution.max_calls.is_none_or(|v| calls <= v as usize)
            && c.execution
                .session_tokens
                .is_none_or(|v| tokens <= v as usize),
        "plan exceeds user session limits"
    );
    fs::create_dir_all(&c.benchmark.output_directory)?;
    fs::create_dir(&dir)?;
    eprintln!("{}", dir.display());
    write_json(&dir.join("plan.json"), &plan)?;
    let mut manifest = json!({"id":id,"plan":fingerprint(&plan),"utc_start":chrono::Utc::now(),"git":git(&["rev-parse","HEAD"]),"dirty":git(&["status","--porcelain"]).map(|s|!s.is_empty()),"source":source_hash(),"lock":ir::hash(include_bytes!("../../../../../Cargo.lock")),"binary":ir::hash(fs::read(std::env::current_exe()?)?),"environment":aether_telemetry::environment("suite".into()),"status":"running","experiments":{}});
    let path = dir.join("manifest.json");
    write_json(&path, &manifest)?;
    let mut session = Session {
        c: &cfg,
        spec: s,
        dir: dir.clone(),
        cancel,
        end: Instant::now() + Duration::from_secs(seconds),
        log: File::create_new(dir.join("records.jsonl"))?,
        sequence: 0,
        meta: json!({}),
    };
    let mut status = "complete";
    for j in &jobs {
        let slot = &mut manifest["experiments"][&j.name];
        if let Some(reason) = &j.skip {
            *slot = json!({"status":"skipped","reason":reason});
            continue;
        }
        if status != "complete" {
            *slot = json!({"status":"incomplete","reason":"earlier interruption"});
            continue;
        }
        session.meta = json!({});
        let (r, resources) = aether_telemetry::monitored_with_snapshot(
            &cfg,
            |_| Ok(()),
            |snapshot| -> Result<()> {
                session.check()?;
                ensure!(
                    !Admission::assess(&cfg, snapshot).denied,
                    "admission rejected"
                );
                if j.max_calls > 0 {
                    live::measure(&mut session, j)
                } else {
                    offline::measure(&mut session, j)
                }
            },
        )?;
        if r.is_ok() && session.meta["skip"].is_string() {
            *slot = json!({"status":"skipped","reason":session.meta["skip"]});
            continue;
        }
        if r.is_err() || resources.sampling_error.is_some() {
            status = if cancel.requested() {
                "cancelled"
            } else if Instant::now() >= session.end {
                "incomplete"
            } else {
                "failed"
            }
        }
        *slot = json!({"status":status,"reason":r.err().map(|e|format!("{e:#}")),"resources":resources,"metadata":session.meta});
        write_json(&path, &manifest)?;
    }
    let mut traces = json!({});
    for entry in fs::read_dir(&dir)? {
        let file = entry?.path();
        if file.extension().is_some_and(|x| x == "jsonl")
            && file.file_name().unwrap() != "records.jsonl"
        {
            traces[file.file_name().unwrap().to_string_lossy().as_ref()] =
                json!(ir::hash(fs::read(&file)?));
        }
    }
    manifest["traces"] = traces;
    manifest["status"] = json!(status);
    manifest["utc_end"] = json!(chrono::Utc::now());
    manifest["journal"] = json!(ir::hash(fs::read(dir.join("records.jsonl"))?));
    write_json(&path, &manifest)?;
    let results = journal::finish(&dir).with_context(|| {
        let cause = manifest["experiments"].as_object().and_then(|all| {
            all.values()
                .find_map(|e| e["reason"].as_str().filter(|_| e["status"] == status))
        });
        format!("suite {status}: {}", cause.unwrap_or("audit failed"))
    })?;
    ensure!(status == "complete", "suite {status}, see manifest");
    Ok(results)
}
