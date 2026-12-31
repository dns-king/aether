//! Offline full-information evaluation and separately gated downstream checks.
use crate::{
    runner::{git, line, source_hash, write_json},
    statistics::describe,
};
use aether_core::Config;
use aether_inference::{Admission, Cancellation};
use aether_policy::*;
use aether_retrieval as ir;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::BufRead,
    path::{Path, PathBuf},
    time::Instant,
};
mod data;
mod downstream;
mod evaluate;
mod simulate;
pub mod suite;
const DEFAULT: Reward = Reward([0.55, 0.25, 0.10, 0.10]);
pub fn plan(stage: &str) -> Value {
    json!({"stage":stage,"seed":42,"features":SCHEMA,"actions":ACTIONS,"splits":{"train":480,"validation":120,"test":180,"shift":120,"manual":7},"rankings":907,"max_selections":7256,"regularization":[0.01,0.1,1.,10.],"margin":[0.,0.01,0.03],"reward":DEFAULT,"development_alpha":[0.,0.1,0.5,1.],"final_seeds":"101..110","overhead_iterations":1000,"retrieval":"lexical, no embeddings","qa":{"questions":18,"conditions":3,"warmups":1,"max_calls":55,"max_samples":2640,"backend":"native","context":2048,"required":"explicit local historical GGUF"},"generation_calls_outside_qa":0})
}
pub fn run(
    c: &Config,
    stage: &str,
    dir: &Path,
    path: Option<&Path>,
    cancel: &Cancellation,
) -> Result<PathBuf> {
    ensure!(!cfg!(debug_assertions), "run a release benchmark");
    let base = c
        .benchmark
        .output_directory
        .join(format!("policy-{stage}-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&base)?;
    let mut manifest = json!({"plan":plan(stage),"source_sha256":source_hash(),"git":git(&["rev-parse","HEAD"]),"dirty":git(&["status","--porcelain"]).map(|s|!s.is_empty()),"lock":fs::read("Cargo.lock").ok().map(ir::hash),"executable":ir::hash(fs::read(std::env::current_exe()?)?),"native":aether_inference::NATIVE,"semantic":ir::SEMANTIC,"vectra":"2b3eebde83d3f0c92749c63a2170ddc98d05f6bf","schema":fingerprint(&SCHEMA),"actions":fingerprint(&ACTIONS),"selector":ir::policy::identity(),"embedding":null,"started":chrono::Utc::now(),"status":"running"});
    let info = base.join("manifest.json");
    write_json(&info, &manifest)?;
    eprintln!("{}", base.display());
    let (result, resources) = aether_telemetry::monitored_with_snapshot(
        c,
        |_| Ok(()),
        |s| -> Result<Value> {
            ensure!(!Admission::assess(c, s).denied, "resource rejection");
            let mut log = File::create_new(base.join("records.jsonl"))?;
            if stage == "dataset" {
                return data::dataset(dir, cancel);
            }
            manifest["dataset"] = serde_json::from_slice(&fs::read(dir.join("dataset.json"))?)?;
            if stage == "train" {
                return evaluate::train(dir, path.context("supply --artifact destination")?);
            }
            let train = data::load(dir, "train")?;
            if stage == "baselines" {
                return evaluate::evaluate(&train, &train, None, &mut log);
            }
            let p = path.context("supply --artifact")?;
            let a = Artifact::load(p, &ir::policy::identity())?;
            let val = data::load(dir, "validation")?;
            ensure!(
                data::digest(&train)? == a.train && data::digest(&val)? == a.validation,
                "training/validation mismatch"
            );
            manifest["artifact"] = json!(fingerprint(&a));
            let test = data::load(dir, "test")?;
            match stage {
                "evaluate" => evaluate::evaluate(&train, &test, Some(&a), &mut log),
                "ablation" => evaluate::ablate(&train, &val, &test, &a),
                "simulate" => simulate::run(
                    &train,
                    &val,
                    &test,
                    &data::load(dir, "shift")?,
                    &a,
                    &mut log,
                ),
                "generalization" => {
                    let mut groups = json!({});
                    for set in ["test", "shift", "manual"] {
                        let rows = data::load(dir, set)?;
                        groups[set] = evaluate::evaluate(&train, &rows, Some(&a), &mut log)?;
                    }
                    let mut missing = test.clone();
                    for r in &mut missing {
                        r.x[10..14].fill(0.)
                    }
                    groups["scores_missing"] =
                        evaluate::evaluate(&train, &missing, Some(&a), &mut log)?;
                    Ok(groups)
                }
                "overhead" => downstream::overhead(c, dir, p, &test, &a, cancel),
                "grounded-qa" => downstream::qa(
                    c,
                    dir,
                    &test,
                    &a,
                    evaluate::best(&train, DEFAULT),
                    cancel,
                    &mut log,
                ),
                _ => anyhow::bail!("invalid study"),
            }
        },
    )?;
    manifest["resources"] = json!(resources);
    manifest["end"] = json!(chrono::Utc::now());
    manifest["error"] = json!(result.as_ref().err().map(|e| format!("{e:#}")));
    manifest["status"] = json!(if result.is_ok() && resources.sampling_error.is_none() {
        "complete"
    } else {
        "failed"
    });
    write_json(&info, &manifest)?;
    write_json(&base.join("summary.json"), &result?)?;
    ensure!(resources.sampling_error.is_none(), "sampler failed");
    Ok(base)
}
