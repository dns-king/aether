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
pub struct Step {
    pub condition: String,
    pub warmup: bool,
    pub round: usize,
    pub stream: bool,
    pub threads: Option<u32>,
    pub limit: u32,
}
#[derive(Serialize, Debug)]
pub struct Plan {
    pub(crate) experiment: Option<String>,
    pub(crate) steps: Vec<Step>,
    pub(crate) tasks: Vec<Task>,
    pub(crate) order: Vec<usize>,
    pub(crate) warmups: usize,
    pub(crate) max_generation_budget: u64,
    pub(crate) rotation_seed: u64,
}
impl Plan {
    pub fn describe(&self, c: &Config) -> Value {
        serde_json::json!({"experiment":self.experiment,"configurations":self.steps.iter().map(|s|&s.condition).collect::<HashSet<_>>().len(),"workloads":self.tasks.len(),"warmups":self.warmups,"measured":self.order.len()-self.warmups,"max_generation_budget":self.max_generation_budget,"model":c.inference.model,"context":c.inference.context_length,"output":c.benchmark.output_directory,"order":self.order.iter().map(|&i|&self.tasks[i].id).collect::<Vec<_>>(),"steps":self.steps})
    }
    pub fn experiment(c: &Config, name: &str) -> Result<Self> {
        ensure!(
            c.benchmark.measured_runs == 3 && c.benchmark.warmup_runs == 1,
            "experiments require three rounds and one warm-up per condition block"
        );
        let ids: &[&str] = match name {
            "streaming" => &["capital", "boxes", "record", "ledger-north"],
            "threads" => &["ticket", "ledger-south", "sum"],
            "output-budget" => &["ticket", "boxes", "inventory", "record"],
            _ => anyhow::bail!("unknown experiment"),
        };
        ensure!(
            name != "threads" || c.inference.num_thread.is_none(),
            "thread sweep requires backend default"
        );
        ensure!(
            name != "output-budget" || c.inference.max_output_tokens >= 256,
            "output experiment requires a 256 token ceiling"
        );
        ensure!(
            name != "streaming" || !c.execution.stream,
            "streaming experiment selects both modes"
        );
        let mut p = Self::new(c, BASELINE, false)?;
        p.experiment = Some(name.into());
        p.tasks.retain(|t| ids.contains(&t.id.as_str()));
        p.tasks.sort_by_key(|t| ids.iter().position(|&x| x == t.id));
        ensure!(p.tasks.len() == ids.len(), "missing experiment fixture");
        p.order.clear();
        p.steps.clear();
        let n = ids.len();
        let mut add = |round: usize, index: usize, k: usize, warmup: bool| {
            let mut s = Step {
                condition: String::new(),
                warmup,
                round,
                stream: c.execution.stream,
                threads: c.inference.num_thread,
                limit: p.tasks[index].max_tokens,
            };
            s.condition = match name {
                "threads" => {
                    s.threads = [None, Some(2), Some(4), Some(6), Some(8), Some(12)][k];
                    s.threads
                        .map_or("default".into(), |t| format!("threads-{t}"))
                }
                "streaming" => {
                    s.stream = k == 1;
                    if s.stream { "stream" } else { "batch" }.into()
                }
                _ => {
                    s.limit = [64, 128, 256][k];
                    format!("limit-{}", s.limit)
                }
            };
            p.order.push(index);
            p.steps.push(s);
        };
        let seed = p.rotation_seed as usize;
        match name {
            "threads" => {
                for (round, order) in [[0, 1, 2, 3, 4, 5], [5, 4, 3, 2, 1, 0], [2, 4, 0, 5, 1, 3]]
                    .iter()
                    .enumerate()
                {
                    for &k in order {
                        let k = (k + seed % 6) % 6;
                        add(round, 0, k, true);
                        for i in 0..n {
                            add(round, (i + round + 1) % n, k, false);
                        }
                    }
                }
            }
            _ => {
                let count = if name == "streaming" { 2 } else { 3 };
                for k in 0..count {
                    add(0, 0, k, true);
                }
                for round in 0..3 {
                    for j in 0..n {
                        let i = (j + round + seed % n) % n;
                        for k in 0..count {
                            add(round, i, (i + round + k + seed % count) % count, false);
                        }
                    }
                }
            }
        }
        p.warmups = p.steps.iter().filter(|s| s.warmup).count();
        p.max_generation_budget = p.steps.iter().map(|s| u64::from(s.limit)).sum();
        Ok(p)
    }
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
        let steps = order
            .iter()
            .enumerate()
            .map(|(seq, &t)| Step {
                condition: if c.execution.stream {
                    "stream"
                } else {
                    "batch"
                }
                .into(),
                warmup: seq < warmups,
                round: seq.saturating_sub(warmups) / n,
                stream: c.execution.stream,
                threads: c.inference.num_thread,
                limit: tasks[t].max_tokens,
            })
            .collect();
        Ok(Self {
            experiment: None,
            steps,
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

#[test]
fn matched_plans() {
    let mut c = Config::load(None, |_| None, &[], false).unwrap().0;
    let p = Plan::experiment(&c, "streaming").unwrap();
    assert_eq!((p.warmups, p.request_count()), (2, 26));
    for i in (2..26).step_by(2) {
        assert_eq!(p.order[i], p.order[i + 1]);
        let (a, b) = (&p.steps[i], &p.steps[i + 1]);
        assert_ne!(a.stream, b.stream);
        assert_eq!((a.limit, a.threads), (b.limit, b.threads));
    }
    assert_eq!(
        p.steps[2..].iter().step_by(2).filter(|s| s.stream).count(),
        6
    );
    let p = Plan::experiment(&c, "threads").unwrap();
    assert_eq!(p.warmups, 18);
    let last: HashSet<_> = p
        .steps
        .as_chunks::<24>()
        .0
        .iter()
        .map(|chunk| chunk[23].threads)
        .collect();
    assert_eq!(last.len(), 3);
    for block in p.steps.as_chunks::<4>().0 {
        assert!(block[0].warmup);
        assert!(
            block[1..]
                .iter()
                .all(|s| !s.warmup && s.threads == block[0].threads)
        );
    }
    assert!(Plan::experiment(&c, "output-budget").is_err());
    c.inference.max_output_tokens = 256;
    let p = Plan::experiment(&c, "output-budget").unwrap();
    assert_eq!(p.warmups, 3);
    assert_eq!(p.request_count(), 39);
    for n in [64, 128, 256] {
        assert_eq!(
            p.steps.iter().filter(|s| !s.warmup && s.limit == n).count(),
            12
        );
    }
    assert!(
        p.tasks
            .iter()
            .all(|t| t.max_tokens == 64 && t.check.is_some())
    );
}
