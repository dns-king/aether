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
