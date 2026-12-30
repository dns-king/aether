use crate::{
    Plan, report,
    statistics::{Counts, Group},
};
use aether_core::{Config, Policy};
use aether_inference::{Backend, DigestConflict, Metadata, Request, Residency, Response};
use aether_inference::{Cancellation, Consumer, Execution, InferenceEngine, State};
use aether_telemetry::{self as telemetry, Metrics, Resources, Sample};
use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    process::Command,
};
use uuid::Uuid;

#[derive(Serialize)]
pub struct Record {
    pub execution: Execution,
    pub request_id: String,
    pub started_utc: DateTime<Utc>,
    pub finished_utc: DateTime<Utc>,
    pub before: Residency,
    pub after: Residency,
    pub attempt_seconds: f64,
    pub response: Option<Response>,
    pub metrics: Option<Metrics>,
    pub error: Option<String>,
    pub resources: Resources,
}
pub fn measure(
    c: &Config,
    b: &mut impl Backend,
    q: &Request<'_>,
    sink: impl FnMut(&Sample) -> Result<()> + Send,
) -> Result<Record> {
    measure_controlled(c, b, q, Cancellation::default(), &mut |_| Ok(()), sink)
}
pub fn measure_controlled(
    c: &Config,
    b: &mut impl Backend,
    q: &Request<'_>,
    cancel: Cancellation,
    consumer: &mut Consumer<'_>,
    sink: impl FnMut(&Sample) -> Result<()> + Send,
) -> Result<Record> {
    let mut engine = InferenceEngine::new(b, c, 1, u64::from(c.inference.max_output_tokens))?;
    capture(
        &mut engine,
        c,
        q,
        c.execution.stream,
        cancel,
        consumer,
        sink,
    )
}
fn capture(
    engine: &mut InferenceEngine<'_, impl Backend>,
    c: &Config,
    q: &Request<'_>,
    stream: bool,
    cancel: Cancellation,
    consumer: &mut Consumer<'_>,
    sink: impl FnMut(&Sample) -> Result<()> + Send,
) -> Result<Record> {
    let ((started_utc, finished_utc, result), resources) =
        telemetry::monitored_with_snapshot(c, sink, |snapshot| {
            let utc = Utc::now();
            let result = engine.execute(q, stream, snapshot, cancel, consumer);
            (utc, Utc::now(), result)
        })?;
    let aether_inference::Outcome {
        attempt_seconds,
        before,
        response,
        error,
        after,
        execution,
    } = result?;
    if c.execution.memory_policy != Policy::Observe && !execution.admission.warnings.is_empty() {
        eprintln!("{}", json!({"admission":execution.admission}));
    }
    if resources.aether_over_budget || resources.candidate_sum_over_budget {
        eprintln!(
            "Warning: sampled working set exceeds target (AETHER alone: {}, candidate sum has partial attribution)",
            resources.aether_over_budget
        );
    }
    if after.size_vram_bytes.is_some_and(|n| n > 0) {
        eprintln!("Warning: Ollama reports nonzero VRAM despite CPU request");
    }
    let metrics = response
        .as_ref()
        .map(|r| Metrics::new(&r.timings, r.client_wall_ns));
    Ok(Record {
        execution,
        request_id: q.id.clone(),
        started_utc,
        finished_utc,
        before,
        after,
        attempt_seconds,
        response,
        metrics,
        error,
        resources,
    })
}

pub(crate) fn git(args: &[&str]) -> Option<String> {
    if !Path::new("crates/aether-bench/Cargo.toml").is_file() {
        return None;
    }
    let out = Command::new("git").args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().into())
}
pub(crate) fn source_hash() -> Option<String> {
    let files = git(&[
        "ls-files",
        "--cached",
        "--others",
        "--exclude-standard",
        "--",
        "Cargo.toml",
        "Cargo.lock",
        "apps",
        "configs",
        "fixtures",
        "crates",
    ])?;
    let mut hash = Sha256::new();
    let mut names: Vec<_> = files.lines().collect();
    names.sort_unstable();
    for name in names {
        hash.update(name.as_bytes());
        hash.update([0]);
        hash.update(Sha256::digest(fs::read(name).ok()?));
    }
    Some(format!("{:x}", hash.finalize()))
}
pub(crate) fn fingerprint(v: &impl Serialize) -> Result<String> {
    Ok(format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec_pretty(v)?)
    ))
}
pub(crate) fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(value)?)?;
    fs::rename(tmp, path)?;
    Ok(())
}
pub(crate) fn line(out: &mut impl Write, v: &impl Serialize) -> Result<()> {
    let mut bytes = serde_json::to_vec(v)?;
    bytes.push(b'\n');
    out.write_all(&bytes)?;
    out.flush()?;
    Ok(())
}

pub(crate) fn journal(engine: &mut InferenceEngine<'_, impl Backend>, dir: &Path) -> Result<()> {
    let mut file = File::create_new(dir.join("admissions.jsonl"))?;
    let mut sequence = 0u64;
    engine.set_admission_sink(move |id, before, admission, state| {
        line(&mut file, &json!({"sequence":sequence,"request_id":id,"before":before,"admission":admission,"state":state})).context("admission journal write failed")?;
        sequence += 1;
        Ok(())
    });
    Ok(())
}

pub fn run(c: &Config, backend: &mut impl Backend, meta: &Metadata, p: &Plan) -> Result<PathBuf> {
    run_controlled(c, backend, meta, p, Cancellation::default())
}
pub fn run_controlled(
    c: &Config,
    backend: &mut impl Backend,
    meta: &Metadata,
    p: &Plan,
    cancel: Cancellation,
) -> Result<PathBuf> {
    run_session(c, backend, meta, p, cancel, File::create_new)
}

#[cfg(test)]
fn run_with_samples<W: Write + Send>(
    c: &Config,
    backend: &mut impl Backend,
    meta: &Metadata,
    p: &Plan,
    open: impl FnOnce(PathBuf) -> std::io::Result<W>,
) -> Result<PathBuf> {
    run_session(c, backend, meta, p, Cancellation::default(), open)
}
fn run_session<W: Write + Send>(
    c: &Config,
    backend: &mut impl Backend,
    meta: &Metadata,
    p: &Plan,
    cancel: Cancellation,
    open_samples: impl FnOnce(PathBuf) -> std::io::Result<W>,
) -> Result<PathBuf> {
    c.validate()?;
    anyhow::ensure!(
        meta.model.name == c.inference.model,
        "model differs from plan"
    );
    anyhow::ensure!(
        p.experiment.is_none() || meta.model.digest.is_some(),
        "experiment requires model digest"
    );
    let start = Utc::now();
    let id = Uuid::new_v4().to_string();
    let dir = c
        .benchmark
        .output_directory
        .join(format!("{}-{id}", start.format("%Y%m%dT%H%M%SZ")));
    let order: Vec<_> = p.order.iter().map(|&i| &p.tasks[i].id).collect();
    eprintln!(
        "Model {} | {} workloads | {} warmups | {} measured | at most {} generated tokens\n{}\nOutput {}",
        meta.model.name,
        p.tasks.len(),
        p.warmups,
        order.len() - p.warmups,
        p.max_generation_budget,
        serde_json::to_string(c)?,
        dir.display()
    );
    let env = telemetry::environment(meta.version.clone());
    let config_hash = fingerprint(c)?;
    let mut manifest = json!({
        "schema_version": 3,"experiment":p.experiment,"steps":p.steps,
        "source_sha256":source_hash(),"executable_sha256":format!("{:x}",Sha256::digest(fs::read(std::env::current_exe()?)?)),
        "limitations":["sampled partial attribution","thread count requested only","cache and order effects possible","small samples"],
        "run_id": id,
        "start_utc": start,
        "end_utc": null,
        "status": "running",
        "application_version": telemetry::VERSION,
        "build_profile": telemetry::PROFILE,
        "git_commit": git(&["rev-parse","--verify","HEAD"]),
        "git_dirty": git(&["status","--porcelain"]).map(|s|!s.is_empty()),
        "backend": meta,
        "configuration_sha256": config_hash,
        "workload_sha256": fingerprint(&p.tasks)?,
        "order": order,
        "rotation_seed": p.rotation_seed,
        "warmups": p.warmups,
        "max_generation_budget": p.max_generation_budget
    });
    fs::create_dir_all(&c.benchmark.output_directory)?;
    fs::create_dir(&dir)?;
    let path = dir.join("manifest.json");
    write_json(&path, &manifest)?;
    write_json(&dir.join("configuration.json"), c)?;
    write_json(&dir.join("environment.json"), &env)?;
    write_json(&dir.join("workloads.json"), &p.tasks)?;
    let mut requests = File::create_new(dir.join("requests.jsonl"))?;
    let mut samples = open_samples(dir.join("resource-samples.jsonl"))?;
    let mut totals = Counts::default();
    let mut warm = Counts::default();
    let mut groups = BTreeMap::new();
    let mut failures = vec![];
    let mut vram_observed = false;
    let mut budget_warning = false;
    let mut aether_peak = None;
    let mut backend_peak = None;
    let mut combined_peak = None;
    let mut stop_reason = None;
    let mut engine =
        InferenceEngine::new(backend, c, p.order.len() as u64, p.max_generation_budget)?;
    let mut comparison = crate::comparison::Comparison::default();
    journal(&mut engine, &dir)?;
    for (seq, &index) in p.order.iter().enumerate() {
        let task = &p.tasks[index];
        let step = &p.steps[seq];
        let warmup = step.warmup;
        let mut q = Request::new(&c.inference, &task.prompt, task.system.as_deref());
        q.settings.max_output_tokens = step.limit;
        q.settings.num_thread = step.threads;
        manifest["pending"] = json!({"sequence":seq,"request_id":q.id});
        write_json(&path, &manifest)?;
        let record = match capture(
            &mut engine,
            c,
            &q,
            step.stream,
            cancel.clone(),
            &mut |_| Ok(()),
            |s| line(&mut samples, &json!({"request_id":q.id,"sample":s})),
        ) {
            Ok(record) => record,
            Err(error) => {
                // Pre-call failures have a planned sequence but no attempted chat.
                let conflict = error.downcast_ref::<DigestConflict>();
                stop_reason = Some(json!({
                    "sequence":seq,"request_id":q.id,"phase":"before",
                    "kind":if conflict.is_some() {"digest_conflict"} else if error.to_string()=="admission journal write failed" {"journal_error"} else {"sampling_error"},
                    "digest_conflict":conflict,"detail":format!("{error:#}")
                }));
                break;
            }
        };
        comparison.add(seq, step, &task.id, &record);
        if !record.execution.attempted {
            stop_reason = Some(
                json!({"sequence":seq,"kind":record.execution.state,"detail":record.error,"request_id":q.id}),
            );
            break;
        }
        vram_observed |= record.after.size_vram_bytes.is_some_and(|v| v > 0);
        budget_warning |=
            record.resources.aether_over_budget || record.resources.candidate_sum_over_budget;
        let ok = record.error.is_none();
        let success = record
            .response
            .as_ref()
            .zip(record.metrics.as_ref())
            .filter(|_| ok);
        let correct = success.and_then(|(r, _)| task.validate(&r.text));
        line(
            &mut requests,
            &json!({"sequence":seq,"warmup":warmup,"workload":task.id,"category":task.category,"max_tokens":step.limit,"step":step,"observed_threads":null,"success":ok,"correct":correct,"record":record}),
        )?;
        if warmup {
            warm.add(ok, correct);
        } else {
            totals.add(ok, correct);
            if ok && record.resources.sampling_error.is_none() {
                aether_peak =
                    aether_peak.max(record.resources.sampled_peak_aether_working_set_bytes);
                backend_peak = backend_peak.max(
                    record
                        .resources
                        .sampled_peak_ollama_candidate_working_set_bytes,
                );
                combined_peak =
                    combined_peak.max(record.resources.sampled_peak_aether_plus_candidates_bytes);
            }
            for workload in [None, Some(task.id.clone())] {
                let key = (
                    task.category.clone(),
                    workload,
                    step.limit,
                    step.condition.clone(),
                    record.before.state,
                );
                groups.entry(key).or_insert_with(Group::default).add(
                    success,
                    &record.resources,
                    correct,
                );
            }
        }
        if let Some(error) = &record.error {
            eprintln!("Request {seq} failed: {error}");
            failures.push(seq);
        }
        // Both forms of evidence loss stop even a continue-on-error run.
        // Persist the outcome first, including any response and partial samples.
        let conflict = record.after.digest_conflict.as_ref();
        let sampling = record.resources.sampling_error.as_deref();
        if conflict.is_some() || sampling.is_some() {
            stop_reason = Some(json!({
                "sequence":seq,"request_id":q.id,"phase":"after",
                "kind":if conflict.is_some() {"digest_conflict"} else {"sampling_error"},
                "digest_conflict":conflict,"sampling_error":sampling,
                "detail":conflict.map(ToString::to_string).or_else(||sampling.map(str::to_owned))
            }));
            break;
        }
        if matches!(record.execution.state, State::Cancelled | State::TimedOut) {
            stop_reason =
                Some(json!({"sequence":seq,"kind":record.execution.state,"detail":record.error}));
            break;
        }
        if !ok && !c.benchmark.continue_on_error {
            break;
        }
    }
    let attempted = warm.attempted + totals.attempted;
    let status = if stop_reason.is_some() || attempted < order.len() {
        "incomplete"
    } else if failures.is_empty() {
        "completed"
    } else {
        "completed_with_errors"
    };
    let groups: Vec<Value> = groups
        .into_iter()
        .map(|((category, workload, limit, condition, state), group)| {
            json!({
                "condition":condition,"category": category,
                "workload": workload,
                "max_tokens": limit,
                "residency": state,
                "metrics": group.summary()
            })
        })
        .collect();
    let summary = json!({"experiment":p.experiment,"planned_warmups":p.warmups,"budget":engine.usage(),"comparison":comparison.summary(),
        "status": status,
        "stop_reason": stop_reason,
        "model_digest": meta.model.digest,
        "configuration_sha256": config_hash,
        "context_length": c.inference.context_length,
        "num_thread": c.inference.num_thread,
        "measured": totals.summary(),
        "warmups": warm.summary(),
        "nonzero_vram_observed": vram_observed,
        "working_set_warning": budget_warning,
        "sampled_peak_aether_working_set_bytes":aether_peak,"sampled_peak_ollama_candidate_working_set_bytes": backend_peak,
        "sampled_peak_aether_plus_candidates_bytes": combined_peak,
        "failed_sequences": failures,
        "groups": groups
    });
    manifest["stop_reason"] = json!(stop_reason);
    manifest["attempted"] = json!(attempted);
    manifest["pending"] = Value::Null;
    if stop_reason.is_some() {
        manifest["status"] = json!("incomplete");
        write_json(&path, &manifest)?;
    }
    write_json(&dir.join("summary.json"), &summary)?;
    fs::write(
        dir.join("summary.md"),
        report::render(c, meta, &env, &summary)?,
    )?;
    manifest["status"] = json!(status);
    manifest["end_utc"] = json!(Utc::now());
    write_json(&path, &manifest)?;
    if let Some(reason) = stop_reason {
        anyhow::bail!(
            "incomplete benchmark at sequence {} ({}): {}. See {}",
            reason["sequence"],
            reason["kind"],
            reason["detail"],
            dir.display()
        );
    }
    if !failures.is_empty() {
        return Err(anyhow::anyhow!("{} failed requests", failures.len()))
            .context(format!("see {}", dir.display()));
    }
    Ok(dir)
}

#[cfg(test)]
mod tests;
