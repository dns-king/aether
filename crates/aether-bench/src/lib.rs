#![forbid(unsafe_code)]
mod comparison;
mod report;
pub mod research;
pub mod retrieval;
mod runner;
mod statistics;
mod workload;
pub use runner::{Record, measure, measure_controlled, run, run_controlled};
pub use workload::{BASELINE, HISTORICAL, Plan};

pub mod native;

/// Ollama's reported identity and the hash of its actual GGUF model layer differ.
fn historical_digest(c: &aether_core::Config) -> &'static str {
    if c.inference.backend == "native" {
        "dde5aa3fc5ffc17176b5e8bdc82f587b24b2678c6c66101bf7da77af9f7ccdff"
    } else {
        "a80c4f17acd55265feec403c7aef86be0c25983ab279d83f3bcd3abbcb5b8b72"
    }
}

pub mod policy;
