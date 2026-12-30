#![forbid(unsafe_code)]
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, net::SocketAddr, path::PathBuf};

macro_rules! section {
    ($name:ident { $($key:ident : $ty:ty),* $(,)? }) => {
        #[derive(Clone,Debug,Deserialize,Serialize)]
        #[serde(deny_unknown_fields)]
        pub struct $name { $(pub $key: $ty),* }
    };
}
section!(Runtime {
    execution_mode: String,
    max_concurrent_inference: u32,
    request_timeout_seconds: u64,
    memory_budget_mib: u32
});
section!(Inference {
    backend: String,
    base_url: String,
    model: String,
    context_length: u32,
    max_output_tokens: u32,
    temperature: f64,
    seed: i64,
    num_gpu: u32,
    num_thread: Option<u32>,
    keep_alive_seconds: Option<u32>
});
section!(Telemetry {
    enabled: bool,
    sampling_interval_ms: u64,
    structured_logging: bool
});
section!(Benchmark {
    warmup_runs: u32,
    measured_runs: u32,
    output_directory: PathBuf,
    continue_on_error: bool
});
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Policy {
    Observe,
    Warn,
    Reject,
}
section!(Execution {
    stream: bool, memory_policy: Policy,
    minimum_available_memory_mib:u64, warning_available_memory_mib:u64,
    max_calls:Option<u32>, session_tokens:Option<u64>, session_seconds:Option<u64>
});
section!(GraphLimits {
    max_nodes: usize,
    max_edges: usize,
    max_depth: usize,
    max_operations: usize,
    max_input_bytes: usize,
    max_intermediate_bytes: usize,
    continue_independent: bool
});
section!(Native {
 model_path:String, gpu_layers:u32,threads_batch:Option<u32>, batch_size:u32,micro_batch_size:u32,prefix_cache:bool,reuse_scope:String,exact_fit:bool
});
section!(Config {
    native: Native,
    graph: GraphLimits,
    execution: Execution,
    runtime: Runtime,
    inference: Inference,
    telemetry: Telemetry,
    benchmark: Benchmark
});
pub type Origins = BTreeMap<String, String>;

#[derive(Serialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CpuPolicy {
    BackendDefault,
    Fixed { prompt: u32, generation: u32 },
    Partial,
}
impl Config {
    pub fn cpu_policy(&self) -> CpuPolicy {
        match (self.native.threads_batch, self.inference.num_thread) {
            (None, None) => CpuPolicy::BackendDefault,
            (Some(prompt), Some(generation)) => CpuPolicy::Fixed { prompt, generation },
            _ => CpuPolicy::Partial,
        }
    }
    pub fn load(
        file: Option<&str>,
        env: impl Fn(&str) -> Option<String>,
        cli: &[(&str, String)],
        smoke: bool,
    ) -> Result<(Self, Origins)> {
        Self::load_profile(file, env, cli, smoke, None)
    }
    pub fn load_profile(
        file: Option<&str>,
        env: impl Fn(&str) -> Option<String>,
        cli: &[(&str, String)],
        smoke: bool,
        profile: Option<&str>,
    ) -> Result<(Self, Origins)> {
        let mut table = include_str!("../../../configs/default.toml").parse::<toml::Table>()?;
        let supplied = file.unwrap_or_default().parse::<toml::Table>()?;
        let mut origins = Origins::new();
        if let Some(name) = profile {
            let (context, tokens, seconds) = match name {
                "interactive" => (2048, 128, 60),
                "balanced" => (2048, 256, 120),
                "extended" => (4096, 512, 180),
                _ => anyhow::bail!("unknown execution profile {name}"),
            };
            for (section, key, value) in [
                ("inference", "context_length", toml::Value::from(context)),
                ("inference", "max_output_tokens", tokens.into()),
                ("runtime", "request_timeout_seconds", seconds.into()),
                ("execution", "stream", true.into()),
                ("execution", "max_calls", 1.into()),
            ] {
                table
                    .get_mut(section)
                    .unwrap()
                    .as_table_mut()
                    .unwrap()
                    .insert(key.into(), value);
                origins.insert(format!("{section}.{key}"), name.into());
            }
        }
        for key in supplied.keys() {
            ensure!(table.contains_key(key), "unknown section {key}");
        }
        for (section, values) in table.iter_mut() {
            let entries = values.as_table_mut().context("invalid built-in section")?;
            let optional: &[&str] = match section.as_str() {
                "execution" => &["max_calls", "session_seconds", "session_tokens"],
                "native" => &["threads_batch"],
                "inference" => &["num_thread", "keep_alive_seconds"],
                _ => &[],
            };
            for &name in optional {
                entries.entry(name).or_insert(0.into());
            }
            let mut overrides = supplied
                .get(section)
                .map(|v| {
                    v.as_table()
                        .cloned()
                        .context("expected a configuration table")
                })
                .transpose()?
                .unwrap_or_default();
            for (name, field) in entries.iter_mut() {
                let path = format!("{section}.{name}");
                let var = format!("AETHER_{section}_{name}").to_ascii_uppercase();
                let input = overrides.remove(name);
                let (raw, origin) = if let Some((_, value)) = cli.iter().find(|(k, _)| *k == path) {
                    (Some(value.clone()), "CLI".into())
                } else if let Some(value) = env(&var) {
                    (Some(value), var)
                } else if let Some(value) = input {
                    *field = value;
                    (None, "file".into())
                } else if smoke && path == "benchmark.measured_runs" {
                    *field = 1.into();
                    (None, "smoke".into())
                } else {
                    continue;
                };
                if let Some(value) = raw {
                    *field = if field.is_str() {
                        value.into()
                    } else if field.is_bool() {
                        value.parse::<bool>().with_context(|| path.clone())?.into()
                    } else if field.is_float() {
                        value.parse::<f64>().with_context(|| path.clone())?.into()
                    } else {
                        value.parse::<i64>().with_context(|| path.clone())?.into()
                    };
                }
                origins.insert(path, origin);
            }
            ensure!(
                overrides.is_empty(),
                "unknown {section} fields {:?}",
                overrides.keys().collect::<Vec<_>>()
            );
            for &name in optional {
                if !origins.contains_key(&format!("{section}.{name}")) {
                    entries.remove(name);
                }
            }
        }
        let cfg: Self = table.try_into()?;
        cfg.validate()?;
        Ok((cfg, origins))
    }
    /// Exact mode defers token admission to the fully rendered generation prompt.
    /// Selection still observes the graph byte limit.
    pub fn selection_capacity(&self) -> usize {
        if self.inference.backend == "native" && self.native.exact_fit {
            self.graph.max_input_bytes + self.inference.max_output_tokens as usize + 128
        } else {
            self.inference.context_length as usize
        }
    }
    pub fn validate(&self) -> Result<()> {
        let g = &self.graph;
        ensure!(
            (1..=1024).contains(&g.max_nodes)
                && g.max_edges <= 65536
                && g.max_depth > 0
                && g.max_operations <= 1000000
                && (1..=1048576).contains(&g.max_input_bytes)
                && (1..=16777216).contains(&g.max_intermediate_bytes),
            "invalid graph limits"
        );
        let e = &self.execution;
        ensure!(
            e.minimum_available_memory_mib <= e.warning_available_memory_mib
                && e.warning_available_memory_mib <= u64::MAX / 1048576,
            "invalid memory thresholds"
        );
        ensure!(
            e.max_calls != Some(0)
                && e.session_tokens != Some(0)
                && e.session_seconds
                    .is_none_or(|v| (1..=31536000).contains(&v)),
            "positive session limits required (maximum one year)"
        );
        let i = &self.inference;
        let r = &self.runtime;
        ensure!(
            r.execution_mode == "cpu"
                && i.num_gpu == 0
                && r.max_concurrent_inference == 1
                && matches!(i.backend.as_str(), "ollama" | "native"),
            "only CPU ollama or native with num_gpu=0 and one request at a time is supported"
        );
        ensure!(
            r.memory_budget_mib > 0 && (1..=86400).contains(&r.request_timeout_seconds),
            "positive memory budget and timeout (1..86400 seconds) required"
        );
        ensure!(
            i.backend == "native"
                || !i.model.is_empty()
                    && !i.model.chars().any(|c| c.is_whitespace() || c.is_control()),
            "invalid model identifier"
        );
        if i.backend == "ollama" {
            ensure!(
                !self.native.exact_fit,
                "exact fitting requires native generation"
            );
            let addr = i
                .base_url
                .strip_prefix("http://")
                .and_then(|s| s.parse::<SocketAddr>().ok())
                .context("base_url must be http://<loopback IP>:<port>")?;
            ensure!(
                addr.ip().is_loopback()
                    && addr.port() != 0
                    && i.base_url == format!("http://{addr}"),
                "canonical loopback address required"
            );
        } else {
            let n = &self.native;
            ensure!(
                n.gpu_layers == 0 && i.temperature == 0.0,
                "native supports CPU greedy generation only"
            );
            ensure!(
                n.threads_batch.is_none_or(|x| (1..=1024).contains(&x))
                    && (1..=8192).contains(&n.batch_size)
                    && (1..=n.batch_size).contains(&n.micro_batch_size),
                "invalid native threads or batch sizes"
            );
            ensure!(
                !n.prefix_cache || !n.reuse_scope.trim().is_empty(),
                "prefix cache requires an explicit reuse scope"
            );
        }
        ensure!(
            i.max_output_tokens > 0
                && i.max_output_tokens < i.context_length
                && i.context_length <= i32::MAX as u32,
            "require 0 < max_output_tokens < context_length <= 2147483647"
        );
        ensure!(
            (0.0..=2.0).contains(&i.temperature) && i.seed >= 0,
            "temperature must be 0..2 and seed nonnegative"
        );
        ensure!(
            i.num_thread.is_none_or(|n| (1..=1024).contains(&n)),
            "num_thread must be 1..1024"
        );
        ensure!(
            (1..=86400000).contains(&self.telemetry.sampling_interval_ms),
            "sampling_interval_ms must be 1..86400000"
        );
        let b = &self.benchmark;
        ensure!(
            b.measured_runs > 0 && b.measured_runs <= 10000 && b.warmup_runs <= 10000,
            "require 1..10000 measured runs and 0..10000 warmups"
        );
        ensure!(
            !b.output_directory.as_os_str().is_empty(),
            "empty output_directory"
        );
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn defaults() {
        let (c, o) = Config::load(None, |_| None, &[], false).unwrap();
        assert!(o.is_empty());
        assert_eq!(c.inference.num_thread, None);
        assert_eq!(c.runtime.memory_budget_mib, 8192);
    }
    #[test]
    fn precedence() {
        let file = Some("[inference]\nnum_thread=4\nmodel='file'");
        let env = |k: &str| (k == "AETHER_INFERENCE_MODEL").then(|| "env".into());
        let (c, _) = Config::load(file, env, &[], true).unwrap();
        assert_eq!(c.inference.model, "env");
        assert_eq!(c.inference.num_thread, Some(4));
        assert_eq!(c.benchmark.measured_runs, 1);
        assert_eq!(
            Config::load(file, env, &[("inference.model", "cli".into())], false)
                .unwrap()
                .0
                .inference
                .model,
            "cli"
        );
    }
    #[test]
    fn invalid() {
        for bad in [
            "context_length=0",
            "max_output_tokens=0",
            "max_output_tokens=2048",
            "num_thread=0",
            "num_gpu=1",
            "temperature=nan",
            "model=' '",
            "base_url='http://example.org:80'",
            "base_url='http://127.0.0.1:123@host'",
            "base_url='http://192.168.0.1:80'",
            "[telemetry]\nsampling_interval_ms=0",
            "[benchmark]\nmeasured_runs=0",
            "[runtime]\nrequest_timeout_seconds=0",
        ] {
            assert!(
                Config::load(Some(&format!("[inference]\n{bad}")), |_| None, &[], false).is_err(),
                "{bad}"
            );
        }
    }
}

#[test]
fn profile_layers() {
    for (name, ctx, limit, t) in [
        ("interactive", 2048, 128, 60),
        ("balanced", 2048, 256, 120),
        ("extended", 4096, 512, 180),
    ] {
        let (c, _) = Config::load_profile(None, |_| None, &[], false, Some(name)).unwrap();
        assert_eq!(
            (
                c.inference.context_length,
                c.inference.max_output_tokens,
                c.runtime.request_timeout_seconds
            ),
            (ctx, limit, t)
        );
        assert!(c.execution.stream);
        assert_eq!(c.execution.max_calls, Some(1));
    }
    let (c, _) = Config::load_profile(
        Some("[inference]\nmax_output_tokens=34\ncontext_length=1000\n[execution]\nstream=false"),
        |k| match k {
            "AETHER_INFERENCE_MAX_OUTPUT_TOKENS" => Some("45".into()),
            "AETHER_EXECUTION_STREAM" => Some("true".into()),
            _ => None,
        },
        &[("inference.max_output_tokens", "50".into())],
        false,
        Some("extended"),
    )
    .unwrap();
    assert_eq!(c.inference.context_length, 1000);
    assert_eq!(c.inference.max_output_tokens, 50);
    assert!(c.execution.stream);
    for v in [
        "session_tokens=0",
        "max_calls=0",
        "minimum_available_memory_mib=5000",
        "warning_available_memory_mib=9223372036854775807",
    ] {
        assert!(Config::load(Some(&format!("[execution]\n{v}")), |_| None, &[], false).is_err());
    }
}
