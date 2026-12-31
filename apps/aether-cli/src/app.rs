//! Shared synchronous application boundary. No HTTP runtime is entered here.
use super::{Cancellation, Config, Result, RuntimeBackend};
use aether_execution as ex;
use std::time::Instant;

pub fn generate(
    c: &Config,
    prompt: &str,
    end: Instant,
    cancel: &Cancellation,
    sink: &mut aether_inference::Consumer<'_>,
) -> Result<ex::Generation> {
    let mut backend = RuntimeBackend::new(c)?;
    backend.discover_until(end, cancel.clone())?;
    let mut engine = aether_inference::InferenceEngine::new(
        &mut backend,
        c,
        1,
        c.inference.max_output_tokens.into(),
    )?;
    ex::generate_with_events(c, &mut engine, prompt, end, cancel.clone(), sink)
}
pub fn execute(
    q: ex::TaskRequest<'_>,
    c: &Config,
    cancel: &Cancellation,
    infer: &mut ex::Infer<'_>,
    verified: bool,
) -> ex::Execution {
    if verified {
        ex::coordinated(
            q,
            c,
            cancel,
            infer,
            None,
            Instant::now(),
            Default::default(),
        )
    } else {
        ex::run(q, c, cancel, infer)
    }
}
#[cfg(feature = "dashboard")]
pub mod service;
