use super::*;
use aether_execution as exec;
use aether_inference::{Admission, InferenceEngine};
use aether_retrieval as ir;
use std::{path::Path, time::Instant};

#[derive(Subcommand)]
pub enum Manage {
    Build {
        #[arg(long)]
        root: PathBuf,
        #[arg(long)]
        name: String,
        #[arg(long, default_value = "lexical")]
        mode: ir::Mode,
        #[arg(long)]
        dry_run: bool,
        /// JSON ingestion and chunking settings
        #[arg(long)]
        settings: Option<PathBuf>,
        /// Explicitly replace this named index in a transaction
        #[arg(long)]
        rebuild: bool,
    },
    Update {
        #[arg(long)]
        name: String,
        #[arg(long)]
        dry_run: bool,
    },
    Info {
        #[arg(long)]
        name: String,
    },
    List,
}
#[derive(clap::Args)]
pub struct Query {
    #[arg(long,value_parser=["shadow","learned"],requires="policy_artifact")]
    pub policy_mode: Option<String>,
    #[arg(long, alias = "artifact")]
    pub policy_artifact: Option<PathBuf>,
    #[arg(long)]
    verify: bool,
    #[arg(long, requires = "verify")]
    project_answer: bool,
    #[arg(long,requires="verify",value_parser=["evidence"])]
    recovery: Option<String>,
    #[arg(long, requires = "verify")]
    allow_regeneration: bool,
    #[arg(long)]
    index: String,
    #[arg(long, default_value = "lexical")]
    mode: ir::Mode,
    #[arg(long)]
    top_k: Option<usize>,
    /// JSON retrieval and evidence limits
    #[arg(long)]
    limits: Option<PathBuf>,
    #[arg(long)]
    pub json: bool,
    #[arg(long)]
    trace: bool,
    #[arg(long,value_parser=["legacy","top-k","cost","mmr","knapsack","adaptive"])]
    context_policy: Option<String>,
    #[arg(long,value_parser=["descending","ascending","source","shuffle"])]
    order: Option<String>,
    #[arg(long,value_parser=["historical-v1","compact-v1"])]
    template: Option<String>,
    #[arg(long)]
    context_settings: Option<PathBuf>,
    #[arg(long)]
    memory_scope: Option<String>,
    #[arg(long, visible_alias = "scope-id", requires = "memory_scope")]
    project: Option<String>,
    question: String,
}
pub struct Local {
    pub dir: PathBuf,
    pub model: String,
    pub weights: Option<PathBuf>,
}
pub(super) fn guarded<T>(c: &Config, f: impl FnOnce() -> Result<T>) -> Result<T> {
    let (value, resources) = aether_telemetry::monitored_with_snapshot(
        c,
        |_| Ok(()),
        |s| {
            let decision = Admission::assess(c, s);
            ensure!(!decision.denied, "retrieval memory admission rejected");
            if c.execution.memory_policy != aether_core::Policy::Observe
                && !decision.warnings.is_empty()
            {
                eprintln!("{}", json!({"admission":decision}))
            }
            f()
        },
    )?;
    ensure!(
        resources.sampling_error.is_none(),
        "resource sampling failed"
    );
    value
}
fn info(path: &Path) -> Result<serde_json::Value> {
    let m = ir::info(path)?;
    Ok(
        json!({"manifest":m,"storage_bytes":fs::metadata(path)?.len(),"lexical":true,"identifier":true,"dense_vectors":m.embedding.is_some(),"semantic_feature":ir::SEMANTIC}),
    )
}
impl Local {
    pub(super) fn path(&self, name: &str) -> Result<PathBuf> {
        ensure!(
            !name.is_empty()
                && name.len() <= 80
                && name
                    .bytes()
                    .all(|x| x.is_ascii_alphanumeric() || b"_-".contains(&x)),
            "invalid corpus name"
        );
        let p = self.dir.join(format!("{name}.sqlite"));
        ensure!(!p.is_symlink(), "index cannot be a symlink");
        Ok(p)
    }
    pub(super) fn provider(&self, dense: bool) -> Result<Option<Box<dyn ir::EmbeddingProvider>>> {
        if !dense {
            return Ok(None);
        }
        ensure!(ir::SEMANTIC, "rebuild with --features semantic-search");
        Ok(Some(ir::load(
            self.weights
                .as_deref()
                .context("provide --model-dir for semantic retrieval")?,
            &self.model,
        )?))
    }
    pub fn manage(&self, op: &Manage, c: &Config, cancel: &Cancellation) -> Result<()> {
        let (name, root, dry, dense, settings, rebuild) = match op {
            Manage::List => {
                let mut items = vec![];
                if self.dir.exists() {
                    for item in fs::read_dir(&self.dir)? {
                        let path = item?.path();
                        if path.extension().is_some_and(|x| x == "sqlite") && !path.is_symlink() {
                            items.push(info(&path)?)
                        }
                    }
                }
                println!("{}", json!(items));
                return Ok(());
            }
            Manage::Info { name } => {
                println!("{}", info(&self.path(name)?)?);
                return Ok(());
            }
            Manage::Build {
                name,
                root,
                dry_run,
                mode,
                settings,
                rebuild,
            } => {
                ensure!(
                    !self.path(name)?.exists() || *rebuild,
                    "index exists; update or use --rebuild"
                );
                let cfg = if let Some(path) = settings {
                    serde_json::from_slice(&fs::read(path)?)?
                } else {
                    ir::Settings::default()
                };
                (name, root.clone(), *dry_run, mode.dense(), cfg, *rebuild)
            }
            Manage::Update { name, dry_run } => {
                let path = self.path(name)?;
                let m = ir::info(&path)?;
                (
                    name,
                    ir::source(&path)?,
                    *dry_run,
                    m.embedding.is_some(),
                    m.settings,
                    false,
                )
            }
        };
        let path = self.path(name)?;
        guarded(c, || {
            let provider = self.provider(dense)?;
            if !dry {
                fs::create_dir_all(&self.dir)?;
            }
            let report = ir::Build {
                root: &root,
                path: &path,
                corpus: name,
                settings,
                provider: provider.as_deref(),
                dry,
                rebuild,
            }
            .run(|| {
                ensure!(!cancel.requested(), "indexing cancelled");
                Ok(())
            })?;
            println!(
                "{}",
                json!({"dry_run":dry,"report":report,"index":if report.committed{Some(info(&path)?)}else{None}})
            );
            ensure!(
                report.failed == 0,
                "scan failed; previous generation retained"
            );
            Ok(())
        })
    }
    pub fn query(&self, q: &Query, c: &Config, cancel: Cancellation, ask: bool) -> Result<()> {
        let start = Instant::now();
        ensure!(ask || !q.verify, "verification requires ask");
        ensure!(
            q.mode == ir::Mode::Lexical || (q.policy_mode.is_none() && q.policy_artifact.is_none()),
            "policy requires lexical retrieval"
        );
        ensure!(
            q.memory_scope.is_none() || (!q.allow_regeneration && q.recovery.is_none()),
            "recovery with scoped memory is unavailable"
        );
        let path = self.path(&q.index)?;
        let mut limits: ir::Limits = if let Some(f) = &q.limits {
            serde_json::from_slice(&fs::read(f)?)?
        } else {
            Default::default()
        };
        if let Some(k) = q.top_k {
            limits.top_k = k
        }
        limits.validate()?;
        ensure!(
            !q.question.trim().is_empty() && q.question.len() <= 8192.min(c.graph.max_input_bytes),
            "invalid query"
        );
        guarded(c, || {
            let t = Instant::now();
            let provider = self.provider(q.mode.dense())?;
            let init = t.elapsed().as_nanos();
            let index = ir::Index::open(&path, provider.as_deref())?;
            ensure!(index.manifest.corpus == q.index, "incorrect corpus");
            let frozen = match (&q.policy_artifact, &q.policy_mode) {
                (Some(path), Some(mode)) => {
                    ensure!(
                        mode == "shadow" || q.options()?.is_none(),
                        "learned policy conflicts with fixed settings or memory"
                    );
                    Some(ir::policy::Frozen {
                        model: aether_policy::Artifact::load(path, &ir::policy::identity())?,
                        shadow: mode == "shadow",
                    })
                }
                (None, None) => None,
                _ => anyhow::bail!("supply --policy-mode and --policy-artifact together"),
            };
            let request = exec::Retrieval {
                frozen,
                context: q.options()?,
                memory: self.memory(q)?,
                index: &index,
                provider: provider.as_deref(),
                limits,
                mode: q.mode,
                ask,
            };
            let mut diagnostics = None;
            let result = if q.verify && ask {
                let options = exec::agents::Options {
                    project: q.project_answer,
                    expand: q.recovery.is_some() || q.allow_regeneration,
                    regenerate: q.allow_regeneration,
                };
                let calls = 1 + u64::from(options.regenerate);
                let mut backend = RuntimeBackend::new(c)?;
                let mut pending = Some(&mut backend);
                let mut engine = None;
                exec::coordinated(
                    exec::TaskRequest::text(&q.question),
                    c,
                    &cancel,
                    &mut |prompt, end| {
                        if let Some(b) = pending.take() {
                            b.discover_until(end, cancel.clone())?;
                            engine = Some(InferenceEngine::new(
                                b,
                                c,
                                calls,
                                calls * u64::from(c.inference.max_output_tokens),
                            )?);
                        }
                        let g = exec::generate(
                            c,
                            engine.as_mut().context("missing engine")?,
                            prompt,
                            end,
                            cancel.clone(),
                        )?;
                        let mut diag = g.diagnostics.clone();
                        diag["aether_peak"] =
                            json!(g.resources.sampled_peak_aether_working_set_bytes);
                        diag["combined_peak"] =
                            json!(g.resources.sampled_peak_aether_plus_candidates_bytes);
                        diagnostics = Some(diag);
                        Ok(g)
                    },
                    Some(&request),
                    start,
                    options,
                )
            } else {
                request.run(
                    &q.question,
                    c,
                    &cancel,
                    &mut |prompt, end| {
                        let mut backend = RuntimeBackend::new(c)?;
                        backend.discover_until(end, cancel.clone())?;
                        let mut engine = InferenceEngine::new(
                            &mut backend,
                            c,
                            1,
                            c.inference.max_output_tokens.into(),
                        )?;
                        let g = exec::generate(c, &mut engine, prompt, end, cancel.clone())?;
                        let mut diag = g.diagnostics.clone();
                        diag["aether_peak"] =
                            json!(g.resources.sampled_peak_aether_working_set_bytes);
                        diag["combined_peak"] =
                            json!(g.resources.sampled_peak_aether_plus_candidates_bytes);
                        diagnostics = Some(diag);
                        Ok(g)
                    },
                    start,
                )
            };
            let trace = json!({"graph":result.trace,"embedding_init_ns":if provider.is_some(){init}else{0},"index_open_ns":index.open_ns,"generation":diagnostics});
            if q.json {
                let mut body = json!({"status":result.status,"output":result.output,"timing":result.trace.retrieval,"generation_calls":result.trace.calls,"total_ns":result.trace.total_ns,"reason":result.trace.reason});
                if let Some(advice) = &result.trace.advice {
                    body["policy"] = json!(advice);
                }
                if q.verify {
                    body["agents"] = exec::agents::records(&result.trace);
                }
                if q.trace {
                    body["trace"] = trace
                }
                println!("{body}")
            } else {
                if let Some(advice) = &result.trace.advice {
                    eprintln!("{}", json!(advice));
                }
                if let Some(out) = &result.output {
                    if let Some(report) = out.get("verification") {
                        println!("Verification: {report}\nRecovery: {}", out["recovery"]);
                    }
                    if let Some(report) = out.get("context") {
                        eprintln!("{report}")
                    }
                    if let Some(items) = out.get("memory") {
                        println!("Memory references {items}")
                    }
                    if out["insufficient_evidence"] == true {
                        println!("Insufficient evidence.")
                    }
                    if let Some(answer) = out["generation"]["answer"].as_str() {
                        println!(
                            "Model output: {answer}\nCitation check: {}",
                            out["generation"]["citations"]
                        )
                    }
                    if let Some(items) = out["evidence"].as_array() {
                        for item in items {
                            let ch = &item["chunk"];
                            println!(
                                "{} {} lines {}-{} | rank {} | {:?} {}\n{}",
                                item["citation"],
                                ch["path"],
                                ch["first_line"],
                                ch["last_line"],
                                item["hit"]["rank"],
                                q.mode,
                                item["hit"]["components"],
                                ch["text"]
                            );
                        }
                    }
                }
                eprintln!(
                    "{} ns, {} generation calls",
                    result.trace.total_ns, result.trace.calls
                );
                if q.trace {
                    eprintln!("{trace}")
                }
            }
            ensure!(
                result.status == exec::Status::Completed,
                "{}",
                result.trace.reason.unwrap_or("retrieval incomplete")
            );
            Ok(())
        })
    }
}

#[derive(Subcommand)]
pub enum Inspect {
    Inspect(Query),
    Compare(Query),
}
impl Query {
    fn options(&self) -> Result<Option<ir::context::Options>> {
        if self.context_settings.is_none()
            && self.context_policy.is_none()
            && self.order.is_none()
            && self.template.is_none()
            && self.memory_scope.is_none()
        {
            return Ok(None);
        }
        let mut opt: ir::context::Options = if let Some(path) = &self.context_settings {
            serde_json::from_slice(&fs::read(path)?)?
        } else {
            Default::default()
        };
        if let Some(v) = &self.context_policy {
            opt.policy = serde_json::from_value(json!(v))?
        }
        if let Some(v) = &self.template {
            opt.template = serde_json::from_value(json!(v))?
        }
        if let Some(v) = &self.order {
            opt.order = serde_json::from_value(json!(v))?
        }
        Ok(Some(opt))
    }
}
impl Local {
    fn memory(&self, q: &Query) -> Result<Option<ir::memory::Request>> {
        let Some(name) = &q.memory_scope else {
            return Ok(None);
        };
        let id = if name == "corpus" {
            ensure!(q.project.is_none(), "corpus follows selected index");
            Some(q.index.as_str())
        } else {
            q.project.as_deref()
        };
        Ok(Some(ir::memory::Request {
            scope: ir::memory::Scope::parse(name, id)?,
            path: self.dir.join("memory/records.sqlite"),
        }))
    }
    pub fn inspect(&self, cmd: &Inspect, c: &Config, cancel: &Cancellation) -> Result<()> {
        use ir::context::{Budget, Policy::*};
        let (Inspect::Inspect(q) | Inspect::Compare(q)) = cmd;
        ensure!(
            q.policy_mode.is_none() && q.policy_artifact.is_none(),
            "use policy recommend, search or ask for policy prediction"
        );
        let start = Instant::now();
        let end = exec::deadline(c, start);
        guarded(c, || {
            let mut l: ir::Limits = if let Some(f) = &q.limits {
                serde_json::from_slice(&fs::read(f)?)?
            } else {
                Default::default()
            };
            if let Some(k) = q.top_k {
                l.top_k = k
            }
            l.validate()?;
            let provider = self.provider(q.mode.dense())?;
            let idx = ir::Index::open(&self.path(&q.index)?, provider.as_deref())?;
            ensure!(idx.manifest.corpus == q.index, "corpus mismatch");
            let mut timing = ir::Times::default();
            let hits = idx.rank(q.mode, &q.question, provider.as_deref(), &l, &mut timing)?;
            let mem = if let Some(m) = self.memory(q)? {
                ir::memory::Store::open(&m.path)?.lookup(&m.scope, Some(&idx), &q.question)?
            } else {
                Default::default()
            };
            let mut opt = q.options()?.unwrap_or_default();
            let policies = if matches!(cmd, Inspect::Compare(_)) {
                vec![Legacy, TopK, Cost, Mmr, Knapsack, Adaptive]
            } else {
                vec![opt.policy]
            };
            let mut reports = vec![];
            for policy in policies {
                ensure!(
                    !cancel.requested() && Instant::now() < end,
                    "inspection cancelled or timed out"
                );
                opt.policy = policy;
                let s = idx.optimize(
                    &hits,
                    &q.question,
                    &l,
                    Budget {
                        capacity: c.inference.context_length as usize,
                        reserve: c.inference.max_output_tokens as usize,
                        max_bytes: c.graph.max_input_bytes,
                    },
                    &opt,
                    mem.clone(),
                )?;
                reports.push(json!({"selection":s.report,"mapping":s.documents.iter().map(|e|(&e.citation,&e.chunk.id)).collect::<Vec<_>>(),"memory":s.references}));
            }
            println!(
                "{}",
                json!({"generation_calls":0,"timing":timing,"reports":reports})
            );
            Ok(())
        })
    }
}
