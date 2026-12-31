#![forbid(unsafe_code)]
mod app;
mod retention;
mod retrieve;
#[cfg(feature = "dashboard")]
mod server;
mod task;
use aether_bench::{self as bench, Plan};
use aether_core::Config;
use aether_inference::{Backend, Cancellation, Event, Kind, Request, RuntimeBackend};
use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand, ValueEnum};
use serde_json::json;
use std::io::Write;
use std::{fs, path::PathBuf, process::ExitCode};

#[derive(Parser)]
#[command(
    name = "aether",
    version,
    about = "Measure sequential local CPU inference with Ollama or native llama.cpp"
)]
struct Cli {
    #[arg(long, global = true)]
    backend: Option<String>,
    #[arg(long, global = true)]
    model_path: Option<String>,
    #[arg(long, global = true)]
    threads_batch: Option<u32>,
    #[arg(long, global = true)]
    batch_size: Option<u32>,
    #[arg(long, global = true)]
    micro_batch_size: Option<u32>,
    #[arg(long, global = true)]
    exact_fit: bool,
    #[command(subcommand)]
    command: Action,
    #[arg(long, global = true)]
    model_dir: Option<PathBuf>,
    #[arg(long,global=true,default_value="minilm",value_parser=["minilm","e5"])]
    embedding_model: String,
    #[arg(long, global = true, default_value = ".aether")]
    index_dir: PathBuf,
    #[arg(long, global = true)]
    stream: bool,
    #[arg(long,global=true,value_parser=["interactive","balanced","extended"])]
    execution_profile: Option<String>,
    #[arg(long,global=true,value_parser=["observe","warn","reject"])]
    memory_policy: Option<String>,
    #[arg(long, global = true)]
    session_tokens: Option<u64>,
    #[arg(long, global = true)]
    max_calls: Option<u32>,
    #[arg(long, global = true)]
    session_seconds: Option<u64>,
    /// Partial TOML file, overridden by AETHER_SECTION_FIELD and flags
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    /// Exact tag returned by models list
    #[arg(long, global = true)]
    model: Option<String>,
    #[arg(long, global = true)]
    context: Option<u32>,
    /// Upper bound, also capped by individual benchmark tasks
    #[arg(long, global = true)]
    max_tokens: Option<u32>,
    /// CPU threads, omitted to use the backend default
    #[arg(long, global = true)]
    threads: Option<u32>,
    #[arg(long, global = true)]
    seed: Option<i64>,
    #[arg(long, global = true)]
    temperature: Option<f64>,
    /// HTTP timeout in seconds
    #[arg(long, global = true, visible_alias = "deadline-seconds")]
    timeout: Option<u64>,
    /// HTTP origin with a literal loopback IP and explicit port
    #[arg(long, global = true)]
    base_url: Option<String>,
    #[arg(long, global = true)]
    output: Option<PathBuf>,
    /// Additional dotted setting, e.g. telemetry.enabled=false
    #[arg(long, global = true, value_name = "SECTION.FIELD=VALUE")]
    set: Vec<String>,
}
#[derive(Subcommand)]
enum Action {
    #[cfg(feature = "dashboard")]
    Serve {
        #[arg(long, default_value_t = 8181)]
        port: u16,
        #[arg(long)]
        no_browser: bool,
        #[arg(long)]
        policy_artifact: Option<PathBuf>,
    },
    /// Plan, execute and audit matched benchmark suites.
    Suite {
        #[command(subcommand)]
        command: Suite,
    },
    Policy {
        #[command(subcommand)]
        command: Study,
    },
    Backends {
        #[arg(value_parser=["list"])]
        command: String,
    },
    Model {
        #[arg(value_parser=["inspect"])]
        command: String,
    },
    /// Recheck a synthetic context benchmark directory offline
    Replay {
        #[arg(long)]
        input: PathBuf,
    },
    Agents {
        #[command(subcommand)]
        command: AgentAction,
        #[arg(long, global = true)]
        json: bool,
    },
    Verify {
        #[arg(long)]
        input: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Build, update or inspect an explicit local corpus
    Index {
        #[command(subcommand)]
        command: retrieve::Manage,
    },
    /// Retrieve local evidence without generation
    Search(retrieve::Query),
    /// Inspect or compare evidence without generation
    Context {
        #[command(subcommand)]
        command: retrieve::Inspect,
    },
    /// Explicit local scoped memory
    Memory {
        #[command(subcommand)]
        command: retention::Command,
    },
    /// Ask one evidence-grounded question
    Ask(retrieve::Query),
    /// Route and execute one bounded request
    Run(task::Args),
    /// Classify a request without executing it
    Route(task::Args),
    /// Show a validated execution plan without executing it
    Plan(task::Args),
    /// Check configuration, local hardware, output and model availability
    Doctor,
    /// Show effective configuration and override sources
    Config {
        #[command(subcommand)]
        action: Show,
    },
    /// List installed Ollama tags and metadata
    Models {
        #[command(subcommand)]
        action: List,
    },
    /// Submit a single chat request
    Infer {
        prompt: String,
        #[arg(long)]
        system: Option<String>,
        #[arg(long)]
        json: bool,
        #[arg(long, conflicts_with = "json")]
        jsonl: bool,
    },
    /// Run one sequential condition (smoke by default)
    Bench {
        #[arg(long,value_parser=["native-threads","native-context","native-batch","native-cache","backend-comparison","streaming","threads","output-budget","routing","overhead","selective-inference","retrieval","retrieval-scaling","incremental","grounded-qa","multilingual","context-selection","context-width","distractors","evidence-order","optimizer-qa","selective-memory","prompt-compactness","verification","citation-support","mutations","agent-overhead","verified-qa","recovery"], conflicts_with_all=["profile","workload","runs","warmups"])]
        experiment: Option<String>,
        #[arg(long)]
        dry_run: bool,
        #[arg(long, value_enum, conflicts_with = "workload")]
        profile: Option<Profile>,
        /// JSON array of workload definitions, using baseline repetition defaults
        #[arg(long)]
        workload: Option<PathBuf>,
        #[arg(long)]
        runs: Option<u32>,
        #[arg(long)]
        warmups: Option<u32>,
    },
}
#[derive(Subcommand)]
enum Suite {
    List,
    Run {
        #[arg(long,default_value="smoke",value_parser=["smoke","offline","controlled","full"])]
        profile: String,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        artifact: Option<PathBuf>,
        #[arg(long)]
        dataset: Option<PathBuf>,
        #[arg(long)]
        only: Option<String>,
        #[arg(long)]
        with_ollama: bool,
    },
    Audit {
        #[arg(long)]
        run: PathBuf,
    },
    Report {
        #[arg(long)]
        run: PathBuf,
    },
    Compare {
        #[arg(long)]
        baseline: PathBuf,
        #[arg(long)]
        candidate: PathBuf,
    },
}
#[derive(Subcommand)]
enum Study {
    List,
    Inspect {
        #[arg(long)]
        artifact: PathBuf,
    },
    Recommend(Box<retrieve::Query>),
    #[command(flatten)]
    Experiment(Experiment),
}
#[derive(Subcommand)]
enum Experiment {
    Dataset(StudyArgs),
    Baselines(StudyArgs),
    Train(StudyArgs),
    Evaluate(StudyArgs),
    Ablation(StudyArgs),
    Simulate(StudyArgs),
    Generalization(StudyArgs),
    Overhead(StudyArgs),
    GroundedQa(StudyArgs),
}
#[derive(clap::Args)]
struct StudyArgs {
    #[arg(long)]
    dataset: PathBuf,
    #[arg(long)]
    artifact: Option<PathBuf>,
    #[arg(long)]
    dry_run: bool,
}
#[derive(Subcommand)]
enum AgentAction {
    List,
    Inspect { role: String },
}
#[derive(Subcommand)]
enum Show {
    Show,
}
#[derive(Subcommand)]
enum List {
    List,
}
#[derive(ValueEnum, Clone, Copy)]
enum Profile {
    Smoke,
    Baseline,
    Historical,
}

fn execute(mut cli: Cli) -> Result<()> {
    if let Action::Policy {
        command: Study::Recommend(mut q),
    } = cli.command
    {
        ensure!(q.policy_mode.is_none(), "recommend uses shadow mode");
        q.policy_mode = Some("shadow".into());
        q.json = true;
        cli.command = Action::Search(*q);
    }
    let file = cli
        .config
        .map(fs::read_to_string)
        .transpose()
        .context("read configuration")?;
    let mut flags = vec![];
    macro_rules! flag {
        ($value:expr,$key:literal) => {
            if let Some(v) = $value {
                flags.push(($key, v.to_string()));
            }
        };
    }
    if cli.stream {
        flags.push(("execution.stream", "true".into()));
    }
    flag!(cli.memory_policy, "execution.memory_policy");
    flag!(cli.max_calls, "execution.max_calls");
    flag!(cli.session_tokens, "execution.session_tokens");
    flag!(cli.session_seconds, "execution.session_seconds");
    if matches!(cli.command, Action::Backends { .. }) {
        println!(
            "{}",
            json!({"ollama":true,"native":cfg!(feature="native-llama")})
        );
        return Ok(());
    }
    if matches!(cli.command, Action::Model { .. }) {
        flags.push(("inference.backend", "native".into()));
    } else {
        flag!(cli.backend, "inference.backend");
    }
    flag!(cli.model_path, "native.model_path");
    flag!(cli.threads_batch, "native.threads_batch");
    flag!(cli.batch_size, "native.batch_size");
    flag!(cli.micro_batch_size, "native.micro_batch_size");
    if cli.exact_fit {
        flags.push(("native.exact_fit", "true".into()));
    }
    flag!(cli.model, "inference.model");
    flag!(cli.context, "inference.context_length");
    flag!(cli.max_tokens, "inference.max_output_tokens");
    flag!(cli.threads, "inference.num_thread");
    flag!(cli.seed, "inference.seed");
    flag!(cli.temperature, "inference.temperature");
    flag!(cli.timeout, "runtime.request_timeout_seconds");
    flag!(cli.base_url, "inference.base_url");
    flag!(
        cli.output.as_ref().map(|p| p.display()),
        "benchmark.output_directory"
    );
    let mut smoke = false;
    if let Action::Bench {
        profile,
        workload,
        runs,
        warmups,
        experiment,
        ..
    } = &cli.command
    {
        ensure!(
            cli.execution_profile.is_none(),
            "execution profiles are for infer and config only"
        );
        smoke = experiment.is_none()
            && workload.is_none()
            && matches!(profile, None | Some(Profile::Smoke));
        flag!(runs, "benchmark.measured_runs");
        flag!(warmups, "benchmark.warmup_runs");
    }
    for entry in &cli.set {
        let (key, value) = entry
            .split_once('=')
            .context("--set needs section.field=value")?;
        ensure!(
            !flags.iter().any(|(k, _)| *k == key),
            "duplicate CLI setting {key}"
        );
        flags.push((key, value.into()));
    }
    let (mut c, origins) = Config::load_profile(
        file.as_deref(),
        |k| std::env::var(k).ok(),
        &flags,
        smoke,
        cli.execution_profile.as_deref(),
    )?;
    if matches!(&cli.command,Action::Bench{experiment:Some(n),..} if n=="output-budget")
        && !origins.contains_key("inference.max_output_tokens")
    {
        c.inference.max_output_tokens = 256;
        c.validate()?;
    }
    for (k, _) in flags {
        ensure!(origins.contains_key(k), "unknown CLI setting {k}");
    }
    if matches!(cli.command, Action::Config { .. }) {
        println!(
            "{}",
            serde_json::to_string_pretty(
                &json!({"configuration":c,"overrides":origins,"other_fields":"built-in defaults"})
            )?
        );
        return Ok(());
    }
    let cancel = Cancellation::default();
    if matches!(
        cli.command,
        Action::Suite { .. }
            | Action::Policy { .. }
            | Action::Infer { .. }
            | Action::Bench { .. }
            | Action::Replay { .. }
            | Action::Run(_)
            | Action::Index { .. }
            | Action::Context { .. }
            | Action::Search(_)
            | Action::Ask(_)
    ) {
        let handle = cancel.clone();
        ctrlc::set_handler(move || handle.cancel())?;
    }
    let local = retrieve::Local {
        dir: cli.index_dir,
        model: cli.embedding_model,
        weights: cli.model_dir,
    };
    #[cfg(feature = "dashboard")]
    if let Action::Serve {
        port,
        no_browser,
        policy_artifact,
    } = &cli.command
    {
        let stop = cancel.clone();
        ctrlc::set_handler(move || stop.cancel())?;
        return server::serve(
            c,
            local,
            *port,
            *no_browser,
            policy_artifact.clone(),
            cancel,
        );
    }
    match &cli.command {
        Action::Suite { command } => {
            use bench::policy::suite as s;
            let value = match command {
                Suite::List => s::list(),
                Suite::Run {
                    profile,
                    dry_run,
                    artifact,
                    dataset,
                    only,
                    with_ollama,
                } => s::run(
                    &c,
                    s::Spec {
                        profile,
                        only: only.as_deref(),
                        artifact: artifact.as_deref(),
                        dataset: dataset.as_deref(),
                        weights: local.weights.as_deref(),
                        embedding: &local.model,
                        ollama: *with_ollama,
                    },
                    *dry_run,
                    &cancel,
                )?,
                Suite::Report { run } => {
                    println!("{}", s::report(run)?);
                    return Ok(());
                }
                Suite::Compare {
                    baseline,
                    candidate,
                } => s::compare(baseline, candidate)?,
                Suite::Audit { run } => s::audit(run)?,
            };
            println!("{value}");
            return Ok(());
        }
        Action::Policy { command } => {
            let value = match command {
                Study::List => bench::policy::plan("list"),
                Study::Inspect { artifact } => json!(aether_policy::Artifact::load(
                    artifact,
                    &aether_retrieval::policy::identity()
                )?),
                Study::Recommend(_) => unreachable!(),
                Study::Experiment(exp) => {
                    use Experiment::*;
                    let (name, args) = match exp {
                        Dataset(a) => ("dataset", a),
                        Baselines(a) => ("baselines", a),
                        Train(a) => ("train", a),
                        Evaluate(a) => ("evaluate", a),
                        Ablation(a) => ("ablation", a),
                        Simulate(a) => ("simulate", a),
                        Generalization(a) => ("generalization", a),
                        Overhead(a) => ("overhead", a),
                        GroundedQa(a) => ("grounded-qa", a),
                    };
                    if args.dry_run {
                        json!({"plan":bench::policy::plan(name),"dataset":args.dataset,"artifact":args.artifact,"output":c.benchmark.output_directory})
                    } else {
                        let path = bench::policy::run(
                            &c,
                            name,
                            &args.dataset,
                            args.artifact.as_deref(),
                            &cancel,
                        )?;
                        json!({"directory":path,"summary":path.join("summary.json")})
                    }
                }
            };
            println!("{value}");
            return Ok(());
        }
        Action::Replay { input } => {
            ensure!(!cfg!(debug_assertions), "use release for replay");
            println!("{}", bench::retrieval::replay(&c, input, cancel)?.display());
            return Ok(());
        }
        Action::Agents { command, json } => {
            let mut found = false;
            for role in aether_execution::agents::ROLES {
                if let AgentAction::Inspect { role: name } = command
                    && !name.eq_ignore_ascii_case(&format!("{role:?}"))
                {
                    continue;
                }
                found = true;
                if !json {
                    println!("{role:?} — {}", role.describe()["tools"])
                }
            }
            ensure!(found, "unknown agent");
            if *json {
                println!(
                    "{}",
                    json!(
                        aether_execution::agents::ROLES
                            .into_iter()
                            .filter(|r| match command {
                                AgentAction::List => true,
                                AgentAction::Inspect { role } =>
                                    role.eq_ignore_ascii_case(&format!("{r:?}")),
                            })
                            .map(|r| r.describe())
                            .collect::<Vec<_>>()
                    )
                )
            }
            return Ok(());
        }
        Action::Verify { input, json } => {
            use std::io::Read;
            let mut bytes = vec![];
            fs::File::open(input)?
                .take(131073)
                .read_to_end(&mut bytes)?;
            ensure!(bytes.len() <= 131072, "verification file too large");
            let report = aether_execution::verification::verify(&serde_json::from_slice(&bytes)?)?;
            if *json {
                println!("{}", json!(report))
            } else {
                println!(
                    "Raw: {}\nClaim: {:?}\nFactual: {:?} | citation support: {} | outcome: {:?}\n{:?} {:?}",
                    report.raw,
                    report.claim,
                    report.factual,
                    report.cited_support,
                    report.outcome,
                    report.disposition,
                    report.accepted
                )
            }
            return Ok(());
        }
        Action::Memory { command } => return retention::manage(command, &local, &c),
        Action::Context { command } => return local.inspect(command, &c, &cancel),
        Action::Index { command } => return local.manage(command, &c, &cancel),
        Action::Search(q) | Action::Ask(q) => {
            return local.query(q, &c, cancel, matches!(cli.command, Action::Ask(_)));
        }
        Action::Bench {
            experiment: Some(n),
            dry_run,
            ..
        } if matches!(
            n.as_str(),
            "retrieval"
                | "retrieval-scaling"
                | "incremental"
                | "grounded-qa"
                | "multilingual"
                | "context-selection"
                | "context-width"
                | "distractors"
                | "evidence-order"
                | "optimizer-qa"
                | "selective-memory"
                | "prompt-compactness"
                | "verification"
                | "citation-support"
                | "mutations"
                | "agent-overhead"
                | "verified-qa"
                | "recovery"
        ) =>
        {
            if *dry_run {
                println!("{}", bench::retrieval::plan(n, local.weights.is_some()));
                return Ok(());
            }
            ensure!(!cfg!(debug_assertions), "use a release build");
            let path =
                bench::retrieval::run(&c, n, local.weights.as_deref(), &local.model, cancel)?;
            println!("{}", path.display());
            return Ok(());
        }
        _ => (),
    }
    match cli.command {
        Action::Run(args) => return task::handle(args, task::Mode::Run, &c, cancel),
        Action::Route(args) => return task::handle(args, task::Mode::Route, &c, cancel),
        Action::Plan(args) => return task::handle(args, task::Mode::Plan, &c, cancel),
        _ => (),
    }
    if let Action::Bench {
        experiment: Some(name),
        dry_run,
        ..
    } = &cli.command
        && matches!(
            name.as_str(),
            "routing" | "overhead" | "selective-inference"
        )
    {
        ensure!(
            *dry_run || !cfg!(debug_assertions),
            "use a release build for measurements"
        );
        if *dry_run {
            println!("{}", bench::research::describe(&c, name)?);
        } else {
            println!("{}", bench::research::run(&c, name, cancel)?.display());
        }
        return Ok(());
    }
    if let Action::Bench {
        experiment: Some(name),
        dry_run,
        ..
    } = &cli.command
        && (name.starts_with("native-") || name == "backend-comparison")
    {
        if *dry_run {
            println!("{}", bench::native::plan(&c, name))
        } else {
            println!("{}", bench::native::run(&c, name, cancel)?.display())
        }
        return Ok(());
    }
    let mut backend = RuntimeBackend::new(&c)?;
    match cli.command {
        #[cfg(feature = "dashboard")]
        Action::Serve { .. } => unreachable!(),
        Action::Replay { .. }
        | Action::Agents { .. }
        | Action::Verify { .. }
        | Action::Context { .. }
        | Action::Memory { .. }
        | Action::Index { .. }
        | Action::Search(_)
        | Action::Ask(_)
        | Action::Run(_)
        | Action::Route(_)
        | Action::Plan(_)
        | Action::Config { .. } => {
            unreachable!()
        }
        Action::Suite { .. } | Action::Policy { .. } | Action::Backends { .. } => unreachable!(),
        Action::Model { .. } => println!("{}", backend.inspect()?),
        Action::Doctor => {
            println!(
                "Semantic feature: {} | embedding model: {} | local directory supplied: {}",
                aether_retrieval::SEMANTIC,
                local.model,
                local.weights.as_ref().is_some_and(|p| p.is_dir())
            );
            println!(
                "Configuration valid. CPU requested, num_gpu=0, concurrency=1. Execution device unverified."
            );
            let output = &c.benchmark.output_directory;
            let writable = fs::create_dir_all(output)
                .and_then(|_| tempfile::tempfile_in(output))
                .is_ok();
            println!("Output writable: {writable}");
            let version = backend.health_check();
            println!(
                "{}",
                serde_json::to_string_pretty(&aether_telemetry::environment(
                    version
                        .as_ref()
                        .cloned()
                        .unwrap_or_else(|_| "unavailable".into())
                ))?
            );
            version?;
            let models = backend.list_models()?;
            println!("Installed models: {}", models.len());
            ensure!(
                models.iter().any(|m| m.name == c.inference.model),
                "selected model '{}' unavailable. Run aether models list",
                c.inference.model
            );
            let meta = backend.backend_metadata()?;
            println!("Available: {}", meta.model.name);
            ensure!(writable, "cannot write benchmark directory");
        }
        Action::Models { .. } => {
            println!("{}", serde_json::to_string_pretty(&backend.list_models()?)?)
        }
        Action::Infer {
            prompt,
            system,
            json,
            jsonl,
        } => {
            ensure!(
                !json || !c.execution.stream,
                "--json is incompatible with streaming"
            );
            ensure!(!jsonl || c.execution.stream, "--jsonl requires streaming");
            let q = Request::new(&c.inference, &prompt, system.as_deref());
            let start = std::time::Instant::now();
            let mut out = std::io::stdout().lock();
            let mut consumer = |e: Event<'_>| -> Result<()> {
                if jsonl {
                    writeln!(out, "{}", serde_json::to_string(&e)?)?;
                } else if let Kind::ContentDelta { content } = e.kind {
                    write!(out, "{content}")?;
                }
                out.flush()?;
                Ok(())
            };
            let meta = match backend
                .discover_until(aether_execution::deadline(&c, start), cancel.clone())
            {
                Ok(meta) => meta,
                Err(err) if jsonl => {
                    use aether_inference::{Latency, State, Usage};
                    let budget = Usage {
                        remaining_calls: u64::from(c.execution.max_calls.unwrap_or(1)),
                        remaining_tokens: c
                            .execution
                            .session_tokens
                            .unwrap_or(c.inference.max_output_tokens.into()),
                        ..Usage::default()
                    };
                    consumer(Event {
                        request_id: &q.id,
                        sequence: 0,
                        elapsed_ns: 0,
                        kind: Kind::RequestStarted,
                    })?;
                    consumer(Event {
                        request_id: &q.id,
                        sequence: 1,
                        elapsed_ns: start.elapsed().as_nanos().try_into().unwrap_or(u64::MAX),
                        kind: Kind::Terminal {
                            state: State::Failed,
                            error: Some(&err.to_string()),
                            latency: &Latency::default(),
                            timings: None,
                            done_reason: None,
                            budget: &budget,
                        },
                    })?;
                    return Err(err);
                }
                Err(err) => return Err(err),
            };
            let record =
                bench::measure_controlled(&c, &mut backend, &q, cancel, &mut consumer, |_| Ok(()))?;
            if json {
                writeln!(
                    out,
                    "{}",
                    json!({"backend":meta,"settings":c.inference,"record":record})
                )?;
            } else if !jsonl {
                if !c.execution.stream
                    && record.after.digest_conflict.is_none()
                    && let Some(r) = &record.response
                {
                    writeln!(out, "{}", r.text)?;
                }
                eprintln!(
                    "\nPerformance\n{}",
                    json!({"metrics":record.metrics,"state":record.execution.state,"latency":record.execution.latency})
                );
            }
            if let Some(e) = record.error {
                anyhow::bail!("{e}")
            }
            if let Some(e) = record.resources.sampling_error {
                anyhow::bail!("resource sampling failed: {e}")
            }
        }
        Action::Bench {
            profile,
            workload,
            experiment,
            dry_run,
            ..
        } => {
            ensure!(
                dry_run || !cfg!(debug_assertions),
                "use cargo run --release for benchmarks"
            );
            let input = workload.map(fs::read_to_string).transpose()?;
            let source =
                input
                    .as_deref()
                    .unwrap_or(if matches!(profile, Some(Profile::Historical)) {
                        bench::HISTORICAL
                    } else {
                        bench::BASELINE
                    });
            let p = match experiment {
                Some(name) => Plan::experiment(&c, &name)?,
                None => Plan::new(&c, source, smoke)?,
            };
            if dry_run {
                println!("{}", p.describe(&c));
                return Ok(());
            }
            let meta = backend.backend_metadata()?;
            if c.telemetry.structured_logging {
                eprintln!(
                    "{}",
                    json!({"event":"benchmark_start","model":meta.model.name,"requests":p.request_count()})
                );
            }
            let dir = bench::run_controlled(&c, &mut backend, &meta, &p, cancel)?;
            println!("{}", dir.display());
        }
    }
    Ok(())
}
fn main() -> ExitCode {
    match execute(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("aether: {e:#}");
            ExitCode::FAILURE
        }
    }
}
