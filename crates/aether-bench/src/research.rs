//! Bounded experiments. Only request inputs cross the router boundary.
use crate::{
    runner::{fingerprint, git, line, source_hash, write_json},
    statistics::describe as stats,
};
use aether_core::Config;
use aether_execution::{self as exec, Graph, Intent, Policy, Status, TaskRequest};
use aether_inference::{Cancellation, InferenceEngine, RuntimeBackend, State};
use anyhow::{Result, ensure};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File},
    path::{Path, PathBuf},
    time::Instant,
};
use uuid::Uuid;
mod overhead;
mod selective;
const HELD: &str = include_str!("../../../fixtures/routing/held-out-v1.json");
const DEV: &str = include_str!("../../../fixtures/routing/development-v1.json");
const MIXED: &str = include_str!("../../../fixtures/workloads/selective-v1.json");

pub fn describe(c: &Config, name: &str) -> Result<Value> {
    let mut plan = match name {
        "routing" => {
            json!({"cases":cases()?.len(),"model_calls":0,"split":"held-out-v1","evaluation":"regression_after_initial_evaluation","dataset":serde_json::from_str::<Value>(HELD)?})
        }
        "overhead" => overhead::plan(),
        "selective-inference" => selective::plan(c)?,
        _ => anyhow::bail!("unknown research plan"),
    };
    plan["output"] = json!(c.benchmark.output_directory);
    plan["experiment"] = json!(name);
    Ok(plan)
}
pub fn run(c: &Config, name: &str, cancel: Cancellation) -> Result<PathBuf> {
    c.validate()?;
    let plan = describe(c, name)?;
    let id = Uuid::new_v4().to_string();
    let start = Utc::now();
    let dir = c.benchmark.output_directory.join(format!("{name}-{id}"));
    fs::create_dir_all(&c.benchmark.output_directory)?;
    fs::create_dir(&dir)?;
    eprintln!("Output {}", dir.display());
    let mut manifest = json!({"schema_version":1,"id":id,"start":start,"status":"running","git_commit":git(&["rev-parse","HEAD"]),"dirty":git(&["status","--porcelain"]).map(|s|!s.is_empty()),"source_sha256":source_hash(),"executable_sha256":format!("{:x}",Sha256::digest(fs::read(std::env::current_exe()?)?)),"config_sha256":fingerprint(c)?,"plan_sha256":fingerprint(&plan)?,"router_sha256":format!("{:x}",Sha256::digest(include_bytes!("../../aether-execution/src/router.rs"))),"experiment":name});
    let path = dir.join("manifest.json");
    write_json(&path, &manifest)?;
    write_json(&dir.join("plan.json"), &plan)?;
    write_json(&dir.join("configuration.json"), c)?;
    write_json(
        &dir.join("environment.json"),
        &aether_telemetry::environment("not queried".into()),
    )?;
    let mut file = File::create_new(dir.join("requests.jsonl"))?;
    let result = match name {
        "routing" => evaluate(c, &mut file, &cancel),
        "overhead" => overhead::run(c, &mut file, &cancel),
        _ => selective::run(c, &dir, &mut file, cancel),
    };
    manifest["end"] = json!(Utc::now());
    match result {
        Ok(summary) => {
            write_json(&dir.join("summary.json"), &summary)?;
            let complete = summary["incomplete"] != true;
            manifest["status"] = json!(if complete { "completed" } else { "incomplete" });
            write_json(&path, &manifest)?;
            ensure!(
                complete,
                "run interrupted or failed, inspect {}",
                dir.display()
            );
            eprintln!("{}", json!({"summary":dir.join("summary.json")}));
            Ok(dir)
        }
        Err(err) => {
            manifest["status"] = json!("incomplete");
            manifest["error"] = json!(format!("{err:#}"));
            write_json(&path, &manifest)?;
            Err(err)
        }
    }
}
#[derive(Deserialize, Serialize)]
struct Case {
    input: String,
    structured: bool,
    intent: Intent,
    allowed: Vec<Policy>,
    answer: Option<Value>,
    category: String,
}
fn cases() -> Result<Vec<Case>> {
    let data: Vec<Case> = serde_json::from_str(HELD)?;
    let dev: Vec<Case> = serde_json::from_str(DEV)?;
    let mut seen: HashSet<_> = dev.iter().map(|r| r.input.as_str()).collect();
    ensure!(
        data.len() >= 60
            && data
                .iter()
                .all(|r| !r.allowed.is_empty() && seen.insert(&r.input)),
        "split overlap, duplicate or missing labels"
    );
    Ok(data)
}
fn ratio(a: f64, b: f64) -> Option<f64> {
    (b > 0.).then(|| a / b)
}
fn evaluate(c: &Config, file: &mut File, cancel: &Cancellation) -> Result<Value> {
    let mut matrix: BTreeMap<Intent, BTreeMap<Intent, usize>> = BTreeMap::new();
    let (
        mut intents,
        mut policies,
        mut right,
        mut selected,
        mut wanted,
        mut tp,
        mut answers,
        mut checked,
        mut unnecessary,
    ) = (
        0usize, 0usize, 0usize, 0usize, 0usize, 0usize, 0usize, 0usize, 0usize,
    );
    let mut times = vec![];
    let mut splits = BTreeMap::new();
    let data = cases()?;
    for (i, r) in data.iter().enumerate() {
        ensure!(!cancel.requested(), "cancelled");
        let q = TaskRequest {
            input: &r.input,
            structured: r.structured,
            deterministic_only: false,
        };
        let start = Instant::now();
        let d = exec::route(q, c);
        let ns = start.elapsed().as_nanos() as u64;
        times.push(ns as f64);
        let a = d.intent == r.intent;
        let b = r.allowed.contains(&d.policy);
        let det = d.policy == Policy::Deterministic;
        let expected = r.allowed.contains(&Policy::Deterministic);
        let unnecessary_call = expected && d.expected_calls > 0;
        intents += usize::from(a);
        policies += usize::from(b);
        right += usize::from(a && b);
        selected += usize::from(det);
        wanted += usize::from(expected);
        tp += usize::from(det && a && b);
        unnecessary += usize::from(unnecessary_call);
        *matrix
            .entry(r.intent)
            .or_default()
            .entry(d.intent)
            .or_default() += 1;
        let output = det
            .then(|| exec::run(q, c, cancel, &mut |_, _| unreachable!()).output)
            .flatten();
        let pass = r.answer.as_ref().filter(|_| det).map(|x| {
            output
                .as_ref()
                .is_some_and(|v| v == x || v.is_number() && v.as_f64() == x.as_f64())
        });
        checked += usize::from(pass.is_some());
        answers += usize::from(pass == Some(true));
        let counts = splits
            .entry(if r.structured {
                "structured"
            } else {
                "natural"
            })
            .or_insert([0usize; 4]);
        counts[0] += 1;
        counts[1] += usize::from(a && b);
        counts[2] += usize::from(det);
        counts[3] += usize::from(det && !(a && b));
        line(
            file,
            &json!({"index":i,"expected":r.intent,"allowed":r.allowed,"category":r.category,"structured":r.structured,"decision":d,"routing_ns":ns,"correct":a&&b,"incorrect_deterministic":det&&!(a&&b),"unnecessary_inference":unnecessary_call,"answer_correct":pass,"output":output}),
        )?;
    }
    let n = data.len() as f64;
    Ok(
        json!({"cases":data.len(),"correct":right,"intent_accuracy":intents as f64/n,"policy_accuracy":policies as f64/n,"deterministic_precision":ratio(tp as f64,selected as f64),"deterministic_recall":ratio(tp as f64,wanted as f64),"coverage":selected as f64/n,"incorrect_deterministic":selected-tp,"unnecessary_inference":unnecessary,"answers_checked":checked,"answers_correct":answers,"confusion":matrix,"routing_ns":stats(times),"splits_total_correct_selected_unsafe":splits}),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disjoint() {
        let cases = cases().unwrap();
        let prompts: HashSet<_> = cases.iter().map(|r| &r.input).collect();
        for t in serde_json::from_str::<Vec<crate::workload::Task>>(MIXED).unwrap() {
            assert!(!prompts.contains(&t.prompt));
        }
    }
}
