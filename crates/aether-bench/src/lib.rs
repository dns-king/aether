#![forbid(unsafe_code)]
mod report;
mod runner;
mod statistics;
mod workload;
pub use runner::{Record, measure, run};
pub use workload::{BASELINE, HISTORICAL, Plan};
