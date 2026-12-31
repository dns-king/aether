use aether_core::Config;
use aether_inference::{Backend, Cancellation, InferenceEngine, Request, State};
use aether_telemetry::{Resources, monitored_with_snapshot};
use anyhow::Result;
use serde_json::{Value, json};
use std::time::Instant;

/// Output of a single inference node. Only counters and status enter ordinary traces.
pub struct Generation {
    pub text: Option<String>,
    pub state: State,
    pub attempted: bool,
    pub tokens: Option<u64>,
    pub diagnostics: Value,
    pub resources: Resources,
}
pub fn generate(
    c: &Config,
    engine: &mut InferenceEngine<'_, impl Backend>,
    prompt: &str,
    deadline: Instant,
    cancel: Cancellation,
) -> Result<Generation> {
    generate_with_events(c, engine, prompt, deadline, cancel, &mut |_| Ok(()))
}
pub fn generate_with_events(
    c: &Config,
    engine: &mut InferenceEngine<'_, impl Backend>,
    prompt: &str,
    deadline: Instant,
    cancel: Cancellation,
    sink: &mut aether_inference::Consumer<'_>,
) -> Result<Generation> {
    let q = Request::new(&c.inference, prompt, None);
    let (result, resources) = monitored_with_snapshot(
        c,
        |_| Ok(()),
        |snapshot| engine.execute_until(&q, c.execution.stream, snapshot, cancel, sink, deadline),
    )?;
    let out = result?;
    let tokens = out.response.as_ref().and_then(|v| v.timings.eval_count);
    let inconsistent = tokens.is_some_and(|n| n > u64::from(c.inference.max_output_tokens));
    let state = if inconsistent || resources.sampling_error.is_some() {
        State::Failed
    } else {
        out.execution.state
    };
    let attempted = out.execution.attempted;
    let diagnostics = json!({"request_id":q.id,"before":out.before,"after":out.after,"error":out.error,"stop_reason":out.response.as_ref().map(|v|&v.done_reason),"timings":out.response.as_ref().map(|v|&v.timings),"wall_ns":out.response.as_ref().map(|v|v.client_wall_ns),"execution":out.execution});
    let text = out.response.map(|r| r.text);
    Ok(Generation {
        text,
        state,
        attempted,
        tokens,
        diagnostics,
        resources,
    })
}
