use aether_core::Config;
use aether_inference::Metadata;
use aether_telemetry::Environment;
use anyhow::Result;
use serde_json::Value;
use std::fmt::Write;

fn number(v: &Value) -> String {
    v.as_f64()
        .map(|x| format!("{x:.3}"))
        .unwrap_or_else(|| "—".into())
}
pub fn render(c: &Config, m: &Metadata, e: &Environment, s: &Value) -> Result<String> {
    let mut out = format!(
        "# Direct local inference\n\nMeasure direct local chat cost. Status **{}**.\n\n## Environment\n\n```json\n{}\n```\n\n## Method\n\nSequential CPU requests, context {}, base threads {:?} (None means backend default), temperature {}, seed {}. {} warm-up(s) excluded. See manifest steps for condition overrides and order across {} measured repetitions. Sampling enabled {}, interval {} ms.\n\n## Results\n\nMeasured counts and rates\n\n```json\n{}\n```\n\nFailed request indices including warm-ups (zero-based) {}. See local request records for errors.\n\n|Condition|Task|Before|Limit|Success / attempted|Mean client s|Median client s|Mean generation tok/s|Aggregate tok/s|\n|---|---|---|---:|---:|---:|---:|---:|---:|\n",
        s["status"].as_str().unwrap_or("unknown"),
        serde_json::to_string_pretty(&serde_json::json!({"environment":e,"backend":m}))?,
        c.inference.context_length,
        c.inference.num_thread,
        c.inference.temperature,
        c.inference.seed,
        s["planned_warmups"],
        c.benchmark.measured_runs,
        c.telemetry.enabled,
        c.telemetry.sampling_interval_ms,
        serde_json::to_string_pretty(&s["measured"])?,
        s["failed_sequences"]
    );
    for g in s["groups"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|g| !g["workload"].is_null())
    {
        let v = &g["metrics"];
        writeln!(
            out,
            "|{}|{}|{}|{}|{} / {}|{}|{}|{}|{}|",
            g["condition"].as_str().unwrap_or("unknown"),
            g["workload"].as_str().unwrap_or("unknown"),
            g["residency"].as_str().unwrap_or("unknown"),
            g["max_tokens"],
            v["counts"]["successful"],
            v["counts"]["attempted"],
            number(&v["client_seconds"]["mean"]),
            number(&v["client_seconds"]["median"]),
            number(&v["generation_tokens_per_second"]["mean"]),
            number(&v["aggregate_generation_tokens_per_second"])
        )?;
    }
    out.push_str("\nOnly successful calls contribute timings. Aggregate rate divides summed generated tokens by summed generation time for valid pairs. Missing values appear as —. See summary.json for category distributions. P90/P95 are unstable below 100 samples. Prompt caching may reduce evaluated counts. Residency is a snapshot. CPU use is requested, not proven. Working sets are sampled and backend PID attribution is partial. No tool access, grounding or general quality claims.\n");
    let mib = |key: &str| {
        s[key]
            .as_u64()
            .map(|bytes| format!("{:.2} MiB", bytes as f64 / 1048576.0))
            .unwrap_or_else(|| "unavailable".into())
    };
    writeln!(
        out,
        "\n## Sampled working-set peaks\n\nSuccessful measured calls only. Each sum uses processes observed together. Shared pages can count more than once.\n\n- Ollama candidates only — {}\n- AETHER plus Ollama candidates — {}",
        mib("sampled_peak_ollama_candidate_working_set_bytes"),
        mib("sampled_peak_aether_plus_candidates_bytes")
    )?;
    if c.inference.backend == "native" {
        writeln!(
            out,
            "- AETHER including native model — {}. External runners excluded. Sampled tokens include EOG.",
            mib("sampled_peak_aether_working_set_bytes")
        )?;
    }
    if let Some(kind) = s["stop_reason"]["kind"].as_str() {
        let description = match kind {
            "digest_conflict" => {
                "Model digest conflict. Exclude this run from fixed-model comparisons."
            }
            "sampling_error" => "Resource sampling failed. Memory coverage is incomplete.",
            _ => "Execution stopped early. Check admissions and remaining allowance.",
        };
        writeln!(
            out,
            "\n**Stopped at sequence {}.** {description} See the local manifest for details.",
            s["stop_reason"]["sequence"]
        )?;
    }
    if s["nonzero_vram_observed"] == true {
        out.push_str("\n**Warning** Ollama reported nonzero VRAM. Exclude this run from CPU-only comparisons.\n");
    }
    if s["working_set_warning"] == true {
        writeln!(
            out,
            "\n**Warning** Sampled working sets exceeded the {} MiB target. Review PID attribution before drawing conclusions.",
            c.runtime.memory_budget_mib
        )?;
    }
    Ok(out)
}
