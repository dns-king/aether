#![forbid(unsafe_code)]
use aether_bench::{self as bench, Plan};
use aether_core::Config;
use aether_inference::{Backend, Ollama, Request};
use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand, ValueEnum};
use serde_json::json;
use std::{fs, path::PathBuf, process::ExitCode};

#[derive(Parser)]
#[command(
    name = "aether",
    version,
    about = "Measure sequential local CPU inference with Ollama"
)]
struct Cli {
    #[command(subcommand)]
    command: Action,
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
    #[arg(long, global = true)]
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
    /// Submit a single non-streaming chat request
    Infer {
        prompt: String,
        #[arg(long)]
        system: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Run one sequential condition (smoke by default)
    Bench {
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

fn execute(cli: Cli) -> Result<()> {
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
    } = &cli.command
    {
        smoke = workload.is_none() && matches!(profile, None | Some(Profile::Smoke));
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
    let (c, origins) = Config::load(file.as_deref(), |k| std::env::var(k).ok(), &flags, smoke)?;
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
    let mut backend = Ollama::new(&c)?;
    match cli.command {
        Action::Config { .. } => unreachable!(),
        Action::Doctor => {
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
        } => {
            let meta = backend.backend_metadata()?;
            let q = Request::new(&c.inference, &prompt, system.as_deref());
            let record = bench::measure(&c, &mut backend, &q, |_| Ok(()))?;
            if json {
                println!(
                    "{}",
                    json!({"backend":meta,"settings":c.inference,"record":record})
                );
            } else if record.after.digest_conflict.is_none()
                && let Some(r) = &record.response
            {
                println!("{}", r.text);
                eprintln!(
                    "\nPerformance\n{}",
                    serde_json::to_string_pretty(&record.metrics)?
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
            profile, workload, ..
        } => {
            ensure!(
                !cfg!(debug_assertions),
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
            let p = Plan::new(&c, source, smoke)?;
            let meta = backend.backend_metadata()?;
            if c.telemetry.structured_logging {
                eprintln!(
                    "{}",
                    json!({"event":"benchmark_start","model":meta.model.name,"requests":p.request_count()})
                );
            }
            let dir = bench::run(&c, &mut backend, &meta, &p)?;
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
