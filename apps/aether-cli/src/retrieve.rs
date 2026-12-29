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
    json: bool,
    #[arg(long)]
    trace: bool,
    question: String,
}
pub struct Local {
    pub dir: PathBuf,
    pub model: String,
    pub weights: Option<PathBuf>,
}
fn guarded<T>(c: &Config, f: impl FnOnce() -> Result<T>) -> Result<T> {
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
    fn path(&self, name: &str) -> Result<PathBuf> {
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
    fn provider(&self, dense: bool) -> Result<Option<Box<dyn ir::EmbeddingProvider>>> {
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
            let request = exec::Retrieval {
                index: &index,
                provider: provider.as_deref(),
                limits,
                mode: q.mode,
                ask,
            };
            let mut diagnostics = None;
            let result = request.run(
                &q.question,
                c,
                &cancel,
                &mut |prompt, end| {
                    let mut backend = Ollama::new(c)?;
                    backend.discover_until(end, cancel.clone())?;
                    let mut engine = InferenceEngine::new(
                        &mut backend,
                        c,
                        1,
                        c.inference.max_output_tokens.into(),
                    )?;
                    let g = exec::generate(c, &mut engine, prompt, end, cancel.clone())?;
                    diagnostics = Some(g.diagnostics.clone());
                    Ok(g)
                },
                start,
            );
            let trace = json!({"graph":result.trace,"embedding_init_ns":if provider.is_some(){init}else{0},"index_open_ns":index.open_ns,"generation":diagnostics});
            if q.json {
                let mut body = json!({"status":result.status,"output":result.output,"timing":result.trace.retrieval,"generation_calls":result.trace.calls,"total_ns":result.trace.total_ns,"reason":result.trace.reason});
                if q.trace {
                    body["trace"] = trace
                }
                println!("{body}")
            } else {
                if let Some(out) = &result.output {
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
