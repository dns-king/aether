use aether_core::Config;
use anyhow::{Result, anyhow};
use chrono::{DateTime, Utc};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use sysinfo::{MINIMUM_CPU_UPDATE_INTERVAL, ProcessRefreshKind, ProcessesToUpdate, System};

pub const PROFILE: &str = env!("AETHER_PROFILE");
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
#[derive(Serialize, Debug)]
pub struct Environment {
    pub os: Option<String>,
    pub cpu: Option<String>,
    pub physical_cores: Option<usize>,
    pub logical_processors: usize,
    pub total_physical_bytes: u64,
    pub available_physical_bytes: u64,
    pub application_version: &'static str,
    pub compiler: Option<&'static str>,
    pub profile: &'static str,
    pub backend_version: String,
}
pub fn environment(backend_version: String) -> Environment {
    let mut sys = System::new();
    sys.refresh_memory();
    sys.refresh_cpu_usage();
    Environment {
        os: System::long_os_version(),
        cpu: sys.cpus().first().map(|c| c.brand().into()),
        physical_cores: System::physical_core_count(),
        logical_processors: sys.cpus().len(),
        total_physical_bytes: sys.total_memory(),
        available_physical_bytes: sys.available_memory(),
        application_version: VERSION,
        compiler: option_env!("AETHER_RUSTC"),
        profile: PROFILE,
        backend_version,
    }
}

#[derive(Serialize, Debug, Clone)]
pub struct ProcessSample {
    pub pid: u32,
    pub parent_pid: Option<u32>,
    pub process_name: String,
    pub working_set_bytes: u64,
    pub virtual_memory_bytes: u64,
    pub cpu_percent: Option<f32>,
}
#[derive(Serialize, Debug, Clone)]
pub struct Sample {
    pub utc: DateTime<Utc>,
    pub available_physical_bytes: u64,
    pub system_cpu_percent: Option<f32>,
    pub aether: Option<ProcessSample>,
    pub ollama_candidates: Vec<ProcessSample>,
    pub backend_attribution: &'static str,
}
#[derive(Default, Serialize, Debug)]
pub struct Resources {
    /// A failed sample after generation started must not discard the call's outcome.
    pub sampling_error: Option<String>,
    pub minimum_available_bytes: Option<u64>,
    pub mean_system_cpu_percent: Option<f64>,
    cpu_samples: u64,
    pub sample_count: usize,
    pub initial: Option<Sample>,
    pub final_sample: Option<Sample>,
    pub sampled_peak_aether_working_set_bytes: Option<u64>,
    pub sampled_peak_candidate_working_set_by_pid: BTreeMap<u32, u64>,
    /// Largest simultaneous sum, never a sum of per-PID maxima.
    pub sampled_peak_ollama_candidate_working_set_bytes: Option<u64>,
    pub sampled_peak_aether_plus_candidates_bytes: Option<u64>,
    pub aether_over_budget: bool,
    pub candidate_sum_over_budget: bool,
}
impl Resources {
    fn add(&mut self, s: Sample, budget: u64) {
        self.sample_count += 1;
        self.minimum_available_bytes = Some(
            self.minimum_available_bytes
                .unwrap_or(u64::MAX)
                .min(s.available_physical_bytes),
        );
        if let Some(cpu) = s.system_cpu_percent {
            self.cpu_samples += 1;
            let avg = self.mean_system_cpu_percent.get_or_insert(0.);
            *avg += (f64::from(cpu) - *avg) / self.cpu_samples as f64;
        }
        self.initial.get_or_insert_with(|| s.clone());
        let mut backend = 0;
        if let Some(p) = &s.aether {
            self.sampled_peak_aether_working_set_bytes = self
                .sampled_peak_aether_working_set_bytes
                .max(Some(p.working_set_bytes));
            self.aether_over_budget |= p.working_set_bytes > budget;
        }
        for p in &s.ollama_candidates {
            let peak = self
                .sampled_peak_candidate_working_set_by_pid
                .entry(p.pid)
                .or_default();
            *peak = (*peak).max(p.working_set_bytes);
            backend += p.working_set_bytes;
        }
        if s.backend_attribution == "complete" {
            backend = 0;
        } else if !s.ollama_candidates.is_empty() {
            self.sampled_peak_ollama_candidate_working_set_bytes = self
                .sampled_peak_ollama_candidate_working_set_bytes
                .max(Some(backend));
            if let Some(own) = &s.aether {
                let combined = backend + own.working_set_bytes;
                self.sampled_peak_aether_plus_candidates_bytes = self
                    .sampled_peak_aether_plus_candidates_bytes
                    .max(Some(combined));
            }
        }
        self.candidate_sum_over_budget |=
            backend + s.aether.as_ref().map_or(0, |p| p.working_set_bytes) > budget;
        self.final_sample = Some(s);
    }
}
fn is_ollama(name: &str) -> bool {
    name.eq_ignore_ascii_case("ollama.exe") || name.eq_ignore_ascii_case("ollama")
}

fn is_child_runner(name: &str) -> bool {
    name.eq_ignore_ascii_case("llama-server.exe") || name.eq_ignore_ascii_case("llama-server")
}

// The generic llama.cpp executable can also belong to unrelated applications.
// Resolve the current parent only for this name, using the same process snapshot.
fn is_candidate(name: &str, ollama_parent: impl FnOnce() -> bool) -> bool {
    is_ollama(name)
        || name.eq_ignore_ascii_case("ollama_llama_server.exe")
        || name.eq_ignore_ascii_case("ollama_llama_server")
        || (is_child_runner(name) && ollama_parent())
}

fn valid_parent(name: &str, parent_start: u64, child_start: u64) -> bool {
    is_ollama(name) && parent_start <= child_start
}

#[derive(Default)]
struct Monitor {
    sys: System,
    last: Option<Instant>,
    previous: BTreeMap<u32, u64>,
}
impl Monitor {
    fn sample(&mut self) -> Sample {
        let now = Instant::now();
        let ready = self
            .last
            .is_some_and(|t| now.duration_since(t) >= MINIMUM_CPU_UPDATE_INTERVAL);
        let refresh = ready || self.last.is_none();
        let mut kind = ProcessRefreshKind::nothing().with_memory();
        if refresh {
            self.sys.refresh_cpu_usage();
            self.last = Some(now);
            kind = kind.with_cpu();
        }
        self.sys.refresh_memory();
        self.sys
            .refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
        let mut aether = None;
        let mut candidates = vec![];
        let mut current = BTreeMap::new();
        for (id, p) in self.sys.processes() {
            let pid = id.as_u32();
            let own = pid == std::process::id();
            let name = p.name().to_string_lossy();
            if !own
                && !is_candidate(&name, || {
                    p.parent()
                        .and_then(|id| self.sys.process(id))
                        .is_some_and(|parent| {
                            valid_parent(
                                &parent.name().to_string_lossy(),
                                parent.start_time(),
                                p.start_time(),
                            )
                        })
                })
            {
                continue;
            }
            current.insert(pid, p.start_time());
            let cpu_percent =
                (ready && self.previous.get(&pid) == Some(&p.start_time())).then(|| p.cpu_usage());
            let sample = ProcessSample {
                pid,
                process_name: name.into_owned(),
                parent_pid: p.parent().map(|id| id.as_u32()),
                working_set_bytes: p.memory(),
                virtual_memory_bytes: p.virtual_memory(),
                cpu_percent,
            };
            if own {
                aether = Some(sample)
            } else {
                candidates.push(sample)
            }
        }
        if refresh {
            self.previous = current;
        }
        Sample {
            utc: Utc::now(),
            available_physical_bytes: self.sys.available_memory(),
            system_cpu_percent: ready.then(|| self.sys.global_cpu_usage()),
            aether,
            backend_attribution: if candidates.is_empty() {
                "unavailable"
            } else if candidates.iter().any(|p| is_child_runner(&p.process_name)) {
                "partial_name_and_parent_match"
            } else {
                "partial_name_match"
            },
            ollama_candidates: candidates,
        }
    }
}

// Capture the first snapshot synchronously. Dropping the sender wakes the sampler even on unwind.
pub fn monitored<T>(
    config: &Config,
    sink: impl FnMut(&Sample) -> Result<()> + Send,
    call: impl FnOnce() -> T,
) -> Result<(T, Resources)> {
    monitored_with_snapshot(config, sink, |_| call())
}
pub fn monitored_with_snapshot<T>(
    config: &Config,
    mut sink: impl FnMut(&Sample) -> Result<()> + Send,
    call: impl FnOnce(aether_inference::Snapshot) -> T,
) -> Result<(T, Resources)> {
    let mut resources = Resources::default();
    let mut monitor = Monitor::default();
    let observe = |monitor: &mut Monitor| {
        let mut sample = monitor.sample();
        if config.inference.backend == "native" {
            sample.backend_attribution = "complete";
        }
        sample
    };
    let initial = observe(&mut monitor);
    let snapshot = aether_inference::Snapshot {
        available_bytes: Some(initial.available_physical_bytes),
        working_set_bytes: initial
            .aether
            .iter()
            .chain(
                initial
                    .ollama_candidates
                    .iter()
                    .filter(|_| config.inference.backend != "native"),
            )
            .map(|p| p.working_set_bytes)
            .reduce(u64::saturating_add),
        attribution: initial.backend_attribution,
    };
    if !config.telemetry.enabled {
        return Ok((call(snapshot), resources));
    }
    let interval = Duration::from_millis(config.telemetry.sampling_interval_ms);
    let budget = u64::from(config.runtime.memory_budget_mib) * 1024 * 1024;
    sink(&initial).map_err(|e| e.context("initial resource sample failed"))?;
    resources.add(initial, budget);
    let mut capture = || -> Result<()> {
        let sample = observe(&mut monitor);
        sink(&sample)?;
        resources.add(sample, budget);
        Ok(())
    };
    let (value, sampling) = thread::scope(|scope| {
        let (stop, rx) = mpsc::channel::<()>();
        let handle = scope.spawn(move || {
            while matches!(
                rx.recv_timeout(interval),
                Err(mpsc::RecvTimeoutError::Timeout)
            ) {
                capture()?;
            }
            capture()
        });
        let result = call(snapshot);
        drop(stop);
        let sampling = handle
            .join()
            .unwrap_or_else(|_| Err(anyhow!("resource sampler panicked")));
        (result, sampling)
    });
    resources.sampling_error = sampling.err().map(|e| format!("{e:#}"));
    Ok((value, resources))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ollama_child_runner_is_counted() {
        assert!(is_candidate("llama-server.exe", || true));
    }
    #[test]
    fn runner_requires_current_ollama_parent() {
        for name in ["llama-server", "LLAMA-SERVER.EXE"] {
            assert!(is_candidate(name, || valid_parent("Ollama.EXE", 10, 11)));
            assert!(!is_candidate(name, || false));
            assert!(!is_candidate(name, || valid_parent("other.exe", 10, 11)));
            assert!(!is_candidate(name, || valid_parent("ollama.exe", 12, 11)));
        }
        assert!(!is_candidate("llama-server.exe.bak", || true));
        assert!(!is_candidate("ollama app.exe", || true));
    }

    #[test]
    fn legacy_processes_remain_candidates() {
        for name in [
            "OLLAMA.EXE",
            "ollama",
            "ollama_llama_server.exe",
            "ollama_llama_server",
        ] {
            assert!(is_candidate(name, || false));
        }
    }

    #[test]
    fn simultaneous_peaks_and_budget_follow_runner_lifetime() {
        let process = |pid, bytes, name: &str, parent_pid| ProcessSample {
            pid,
            working_set_bytes: bytes,
            process_name: name.into(),
            parent_pid,
            virtual_memory_bytes: 0,
            cpu_percent: None,
        };
        let snapshot = |ollama_candidates| Sample {
            utc: Utc::now(),
            available_physical_bytes: 1000,
            system_cpu_percent: None,
            aether: Some(process(1, 10, "aether.exe", None)),
            ollama_candidates,
            backend_attribution: "partial_name_and_parent_match",
        };
        let mut r = Resources::default();
        r.add(snapshot(vec![]), 110);
        assert_eq!(r.sampled_peak_ollama_candidate_working_set_bytes, None);
        assert_eq!(r.sampled_peak_aether_plus_candidates_bytes, None);
        let server = |bytes| process(2, bytes, "ollama.exe", None);
        let runner = |pid, bytes| process(pid, bytes, "llama-server.exe", Some(2));
        r.add(snapshot(vec![server(20), runner(3, 80)]), 110);
        r.add(snapshot(vec![server(15), runner(4, 85)]), 110);
        assert!(!r.candidate_sum_over_budget);
        r.add(snapshot(vec![server(15), runner(4, 90)]), 110);
        r.add(snapshot(vec![server(15)]), 110);
        assert!(r.candidate_sum_over_budget);
        assert!(!r.aether_over_budget);
        assert_eq!(
            r.sampled_peak_candidate_working_set_by_pid,
            BTreeMap::from([(2, 20), (3, 80), (4, 90)])
        );
        assert_eq!(r.sampled_peak_ollama_candidate_working_set_bytes, Some(105));
        assert_eq!(r.sampled_peak_aether_plus_candidates_bytes, Some(115));
    }
    #[test]
    fn terminates_and_aggregates() {
        let (c, _) = Config::load(
            Some("[telemetry]\nsampling_interval_ms=60000"),
            |_| None,
            &[],
            false,
        )
        .unwrap();
        let mut samples = vec![];
        let (v, r) = monitored(
            &c,
            |s| {
                samples.push(s.clone());
                Ok(())
            },
            || 42,
        )
        .unwrap();
        assert_eq!(v, 42);
        assert_eq!(samples.len(), 2);
        assert_eq!(r.sample_count, 2);
        assert_eq!(
            r.sampled_peak_aether_working_set_bytes,
            samples
                .iter()
                .filter_map(|s| Some(s.aether.as_ref()?.working_set_bytes))
                .max()
        );
        assert!(r.initial.unwrap().system_cpu_percent.is_none());
    }

    #[test]
    fn cpu_refresh_and_sampled_budget() {
        let (c, _) = Config::load(
            Some("[telemetry]\nsampling_interval_ms=50\n[runtime]\nmemory_budget_mib=1"),
            |_| None,
            &[],
            false,
        )
        .unwrap();
        let mut valid_cpu = false;
        let (_, r) = monitored(
            &c,
            |s| {
                valid_cpu |= s.system_cpu_percent.is_some()
                    && s.aether.as_ref().and_then(|p| p.cpu_percent).is_some();
                Ok(())
            },
            || thread::sleep(MINIMUM_CPU_UPDATE_INTERVAL + Duration::from_millis(350)),
        )
        .unwrap();
        assert!(valid_cpu);
        assert!(r.sample_count >= 3);
        assert!(r.aether_over_budget);
    }
}
