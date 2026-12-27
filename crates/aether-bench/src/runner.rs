use crate::{
    Plan, report,
    statistics::{Counts, Group},
};
use aether_core::Config;
use aether_inference::{Backend, DigestConflict, Metadata, Request, Residency, Response};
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
    time::Instant,
};
use uuid::Uuid;

#[derive(Serialize)]
pub struct Record {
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
    let before = b.residency();
    if let Some(conflict) = before.digest_conflict {
        return Err(conflict.into());
    }
    let ((started_utc, finished_utc, attempt_seconds, result), resources) =
        telemetry::monitored(c, sink, || {
            let start = Instant::now();
            let utc = Utc::now();
            let result = b.generate(q);
            (utc, Utc::now(), start.elapsed().as_secs_f64(), result)
        })?;
    let after = b.residency();
    if resources.aether_over_budget || resources.candidate_sum_over_budget {
        eprintln!(
            "Warning: sampled working set exceeds target (AETHER alone: {}, candidate sum has partial attribution)",
            resources.aether_over_budget
        );
    }
    if after.size_vram_bytes.is_some_and(|n| n > 0) {
        eprintln!("Warning: Ollama reports nonzero VRAM despite CPU request");
    }
    let (response, mut error) = match result {
        Ok(r) => {
            let error = (!r.done).then(|| "incomplete generation (done=false)".into());
            (Some(r), error)
        }
        Err(e) => (None, Some(format!("{e:#}"))),
    };
    if let Some(conflict) = &after.digest_conflict {
        error = Some(match error {
            Some(reason) => format!("{reason}. {conflict}"),
            None => conflict.to_string(),
        });
    }
    let metrics = response
        .as_ref()
        .map(|r| Metrics::new(&r.timings, r.client_wall_ns));
    Ok(Record {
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

fn git(args: &[&str]) -> Option<String> {
    if !Path::new("crates/aether-bench/Cargo.toml").is_file() {
        return None;
    }
    let out = Command::new("git").args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().into())
}
fn fingerprint(v: &impl Serialize) -> Result<String> {
    Ok(format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec_pretty(v)?)
    ))
}
fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(value)?)?;
    fs::rename(tmp, path)?;
    Ok(())
}
fn line(out: &mut impl Write, v: &impl Serialize) -> Result<()> {
    let mut bytes = serde_json::to_vec(v)?;
    bytes.push(b'\n');
    out.write_all(&bytes)?;
    out.flush()?;
    Ok(())
}

pub fn run(c: &Config, backend: &mut impl Backend, meta: &Metadata, p: &Plan) -> Result<PathBuf> {
    run_with_samples(c, backend, meta, p, File::create_new)
}

fn run_with_samples<W: Write + Send>(
    c: &Config,
    backend: &mut impl Backend,
    meta: &Metadata,
    p: &Plan,
    open_samples: impl FnOnce(PathBuf) -> std::io::Result<W>,
) -> Result<PathBuf> {
    c.validate()?;
    anyhow::ensure!(
        meta.model.name == c.inference.model,
        "model differs from plan"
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
        "schema_version": 1,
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
    let mut backend_peak = None;
    let mut combined_peak = None;
    let mut stop_reason = None;
    for (seq, &index) in p.order.iter().enumerate() {
        let task = &p.tasks[index];
        let warmup = seq < p.warmups;
        let mut q = Request::new(&c.inference, &task.prompt, task.system.as_deref());
        q.settings.max_output_tokens = task.max_tokens;
        manifest["pending"] = json!({"sequence":seq,"request_id":q.id});
        write_json(&path, &manifest)?;
        let record = match measure(c, backend, &q, |s| {
            line(&mut samples, &json!({"request_id":q.id,"sample":s}))
        }) {
            Ok(record) => record,
            Err(error) => {
                // Pre-call failures have a planned sequence but no attempted chat.
                let conflict = error.downcast_ref::<DigestConflict>();
                stop_reason = Some(json!({
                    "sequence":seq,"request_id":q.id,"phase":"before",
                    "kind":if conflict.is_some() {"digest_conflict"} else {"sampling_error"},
                    "digest_conflict":conflict,"detail":format!("{error:#}")
                }));
                break;
            }
        };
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
            &json!({"sequence":seq,"warmup":warmup,"workload":task.id,"category":task.category,"max_tokens":task.max_tokens,"success":ok,"correct":correct,"record":record}),
        )?;
        if warmup {
            warm.add(ok, correct);
        } else {
            totals.add(ok, correct);
            if ok && record.resources.sampling_error.is_none() {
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
                    task.max_tokens,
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
        .map(|((category, workload, limit, state), group)| {
            json!({
                "category": category,
                "workload": workload,
                "max_tokens": limit,
                "residency": state,
                "metrics": group.summary()
            })
        })
        .collect();
    let summary = json!({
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
        "sampled_peak_ollama_candidate_working_set_bytes": backend_peak,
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
