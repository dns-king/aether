use aether_core::Config;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

pub const BASELINE: &str = include_str!("../../../fixtures/workloads/baseline.json");
pub const HISTORICAL: &str = include_str!("../../../fixtures/workloads/historical.json");

#[derive(Serialize, Deserialize, Debug)]
#[serde(rename_all = "lowercase")]
enum Check {
    Exact(String),
    Json(Value),
}
#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Task {
    pub id: String,
    pub version: u32,
    pub category: String,
    description: String,
    group: String,
    pub prompt: String,
    pub system: Option<String>,
    pub max_tokens: u32,
    check: Option<Check>,
}
impl Task {
    pub fn validate(&self, text: &str) -> Option<bool> {
        Some(match self.check.as_ref()? {
            Check::Exact(s) => text.trim() == s,
            Check::Json(v) => serde_json::from_str::<Value>(text).as_ref().ok() == Some(v),
        })
    }
}
#[derive(Serialize, Debug)]
pub struct Plan {
    pub(crate) tasks: Vec<Task>,
    pub(crate) order: Vec<usize>,
    pub(crate) warmups: usize,
    pub(crate) max_generation_budget: u64,
    pub(crate) rotation_seed: u64,
}
impl Plan {
    pub fn request_count(&self) -> usize {
        self.order.len()
    }
    pub fn new(c: &Config, source: &str, smoke: bool) -> Result<Self> {
        c.validate()?;
        let mut tasks: Vec<Task> = serde_json::from_str(source)?;
        if smoke {
            ensure!(tasks.len() >= 3, "smoke needs three tasks");
            tasks.truncate(3);
        }
        let mut ids = HashSet::new();
        for t in &mut tasks {
            ensure!(
                t.version > 0
                    && !t.id.is_empty()
                    && t.id
                        .chars()
                        .all(|ch| ch.is_ascii_alphanumeric() || "-_.".contains(ch))
                    && !t.description.trim().is_empty()
                    && matches!(t.group.as_str(), "short" | "medium" | "long")
                    && ids.insert(t.id.clone())
                    && !t.category.is_empty()
                    && !t.prompt.trim().is_empty()
                    && t.max_tokens > 0,
                "invalid or duplicate workload {}",
                t.id
            );
            t.max_tokens = t.max_tokens.min(c.inference.max_output_tokens);
            if smoke {
                t.max_tokens = t.max_tokens.min(64);
            }
        }
        let n = tasks.len();
        let warmups = c.benchmark.warmup_runs as usize;
        let runs = c.benchmark.measured_runs as usize;
        ensure!(
            n > 0 && n <= (10000 - warmups) / runs,
            "plan must have 1..10000 requests including warmups"
        );
        let rotation_seed = c.inference.seed as u64;
        let offset = rotation_seed as usize % n;
        let mut order: Vec<_> = (0..warmups).map(|i| i % n).collect();
        for r in 0..runs {
            order.extend((0..n).map(|i| (i + offset + r) % n));
        }
        let max_generation_budget = order.iter().map(|&i| u64::from(tasks[i].max_tokens)).sum();
        Ok(Self {
            tasks,
            order,
            warmups,
            max_generation_budget,
            rotation_seed,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fixture_and_scoring() {
        let (c, _) = Config::load(None, |_| None, &[], false).unwrap();
        let p = Plan::new(&c, BASELINE, false).unwrap();
        assert_eq!(p.order.len(), 37);
        assert_eq!(p.order, Plan::new(&c, BASELINE, false).unwrap().order);
        assert_ne!(p.order[1], p.order[13]);
        assert_eq!(p.tasks[0].validate("227\n"), Some(true));
        assert_eq!(
            p.tasks[5].validate(r#"{"count":7,"city":"Durban"}"#),
            Some(true)
        );
        assert_eq!(p.tasks[5].validate("{}"), Some(false));
        assert_eq!(
            Plan::new(&c, HISTORICAL, false).unwrap().tasks[0].validate("anything"),
            None
        );
    }
}
