use super::*;
use aether_execution::{self as execution, Graph, Status, TaskRequest};

use std::io::Read;
#[derive(clap::Args)]
pub struct Args {
    #[arg(long)]
    verified: bool,
    #[arg(required_unless_present = "input", conflicts_with = "input")]
    prompt: Option<String>,
    /// Explicit JSON task file
    #[arg(long)]
    input: Option<PathBuf>,
    #[arg(long)]
    deterministic_only: bool,
    #[arg(long)]
    json: bool,
    /// Include a redacted machine-readable trace
    #[arg(long)]
    trace: bool,
}
#[derive(PartialEq)]
pub enum Mode {
    Route,
    Plan,
    Run,
}
pub fn handle(args: Args, mode: Mode, c: &Config, cancel: Cancellation) -> Result<()> {
    let structured = args.input.is_some();
    let text = if let Some(path) = args.input {
        let mut data = String::new();
        fs::File::open(path)?
            .take(c.graph.max_input_bytes as u64 + 1)
            .read_to_string(&mut data)?;
        data
    } else {
        args.prompt.context("prompt required")?
    };
    let q = TaskRequest {
        input: &text,
        structured,
        deterministic_only: args.deterministic_only,
    };
    let mut out = std::io::stdout().lock();
    if mode != Mode::Run {
        let d = execution::route(q, c);
        if mode == Mode::Plan && d.accepted() {
            let graph = Graph::build(&d)?;
            let schedule = graph.validate(c, &d)?;
            if args.json || args.trace {
                writeln!(
                    out,
                    "{}",
                    json!({"decision":d,"graph":graph,"schedule":schedule,"limits":c.graph})
                )?;
            } else {
                writeln!(
                    out,
                    "{:?} via {:?} • {} generation(s)",
                    d.intent, d.policy, schedule.calls
                )?;
                for node in &graph.nodes {
                    writeln!(
                        out,
                        "{}  {:?}  inputs {:?}  → {:?}",
                        node.id, node.op, node.inputs, node.output
                    )?;
                }
            }
        } else if args.json || args.trace {
            writeln!(out, "{}", json!(d))?;
        } else {
            writeln!(
                out,
                "{:?} via {:?} ({}) — {}. Expected generations {}",
                d.intent, d.policy, d.rule, d.reason, d.expected_calls
            )?;
        }
        ensure!(d.accepted(), "{}", d.reason);
        return Ok(());
    }
    let mut measurement = None;
    let mut infer = |prompt: &str, end| {
        let generation = app::generate(c, prompt, end, &cancel, &mut |_| Ok(()))?;
        if c.execution.memory_policy != aether_core::Policy::Observe {
            eprintln!(
                "{}",
                json!({"admission":generation.diagnostics["execution"]["admission"]})
            );
        }
        measurement = Some(
            json!({"prompt_tokens":generation.diagnostics["timings"]["prompt_eval_count"],"wall_ns":generation.diagnostics["wall_ns"],"aether_peak":generation.resources.sampled_peak_aether_working_set_bytes,"combined_peak":generation.resources.sampled_peak_aether_plus_candidates_bytes}),
        );
        Ok(generation)
    };
    let result = app::execute(q, c, &cancel, &mut infer, args.verified);
    if args.json {
        let mut body =
            json!({"status":result.status,"output":result.output,"reason":result.trace.reason});
        if args.verified {
            body["agents"] = execution::agents::records(&result.trace);
        }
        if args.trace {
            body["trace"] = json!(result.trace);
            if let Some(value) = measurement {
                body["measurement"] = value;
            }
        }
        writeln!(out, "{body}")?;
    } else {
        if let Some(value) = result.output {
            writeln!(out, "{}", execution::display(&value))?;
        }
        if args.trace {
            eprintln!("{}", json!(result.trace));
        }
    }
    ensure!(
        result.status == Status::Completed,
        "{:?} — {}",
        result.status,
        result.trace.reason.unwrap_or("execution incomplete")
    );
    Ok(())
}
