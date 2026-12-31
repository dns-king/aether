//! Bounded CPU studies. Configuration changes reuse weights within each backend block.
use crate::{runner::*, statistics::Group};
use aether_core::Config;
use aether_inference::{Backend, Cancellation, Request, RuntimeBackend};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    path::PathBuf,
    time::{Duration, Instant},
};

pub(crate) type Case = (&'static str, String, u32, Option<&'static str>);
pub(crate) fn cases(name: &str) -> Vec<Case> {
    let fact = (
        "short",
        "What is the capital of France? Return only its name.".into(),
        8,
        Some("Paris"),
    );
    let generation = (
        "decode",
        "List integers from 1 through 100, separated by commas.".into(),
        24,
        None,
    );
    let lookup = |k| {
        format!(
            "{}The final code is 731. Return only the final code.",
            "Record archived. ".repeat(k)
        )
    };
    let prompt = ("prompt", lookup(96), 6, Some("731"));
    match name{
 "backend-comparison"=>vec![fact,("medium",lookup(24),6,Some("731")),prompt,generation,("grounded","[S1] The active port is 8541.\nWhich port is active? Reply with number and citation like 1234 [S1].".into(),16,Some("8541 [S1]"))],
 "native-threads"=>vec![prompt,generation],
 "native-cache"=>vec![prompt.clone(),("identical",lookup(96),6,Some("731")),("partial",lookup(96).replace("Return only","Give only"),6,Some("731")),("shorter",lookup(12),6,Some("731")),fact,("mapping","[S2] red [S1] blue. Which color is S1? Color only.".into(),6,Some("blue")),("remap","[S1] red [S2] blue. Which color is S1? Color only.".into(),6,Some("red")),("system",lookup(12),6,Some("731")),("scope",lookup(12),6,Some("731"))],
 _=>vec![prompt]
 }
}
fn conditions(c: &Config, name: &str) -> Vec<(String, Config)> {
    let mut base = c.clone();
    let i = &mut base.inference;
    i.backend = "native".into();
    i.temperature = 0.;
    i.seed = 42;
    i.context_length = 2048;
    i.num_thread = Some(4);
    base.native.threads_batch = Some(8);
    base.native.batch_size = 256;
    base.native.micro_batch_size = 128;
    base.native.prefix_cache = false;
    let mut v = vec![];
    match name {
        "backend-comparison" => {
            base.native.threads_batch = Some(4);
            v.push(("native".into(), base.clone()));
            base.inference.backend = "ollama".into();
            v.push(("ollama".into(), base));
        }
        "native-threads" => {
            for (p, g) in [(0, 0), (4, 4), (8, 4), (8, 8), (12, 4), (12, 8), (12, 12)] {
                base.inference.num_thread = (g > 0).then_some(g);
                base.native.threads_batch = (p > 0).then_some(p);
                v.push((format!("p{p}-g{g}"), base.clone()))
            }
        }
        "native-context" => {
            for n in [1024, 2048, 4096] {
                base.inference.context_length = n;
                v.push((n.to_string(), base.clone()))
            }
        }
        "native-batch" => {
            for n in [64, 128, 256, 512] {
                base.native.batch_size = n;
                base.native.micro_batch_size = 64;
                v.push((n.to_string(), base.clone()))
            }
        }
        "native-cache" => {
            for enabled in [false, true] {
                base.native.prefix_cache = enabled;
                base.native.reuse_scope = "synthetic-A".into();
                v.push((format!("reuse-{enabled}"), base.clone()))
            }
        }
        _ => unreachable!(),
    }
    v
}
pub fn plan(c: &Config, name: &str) -> Value {
    let conditions = conditions(c, name);
    let cases = cases(name);
    let count = conditions.len() * cases.len();
    let reps = c.benchmark.measured_runs;
    let warm = c.benchmark.warmup_runs;
    let blocks = conditions.len() + usize::from(name == "backend-comparison" && reps > 1);
    let settings:Vec<_>=conditions.iter().map(|(id,c)|json!({"id":id,"backend":c.inference.backend,"model":c.inference.model,"context":c.inference.context_length,"prompt_threads":c.native.threads_batch,"generation_threads":c.inference.num_thread,"batch":c.native.batch_size,"micro":c.native.micro_batch_size,"cache":c.native.prefix_cache})).collect();
    json!({"experiment":name,"conditions":settings,"cases":cases,"required":"local Llama 3 GGUF; comparison also needs installed Ollama tag","gguf_present":std::path::Path::new(&c.native.model_path).is_file(),"sha256":"computed at load","warmups":blocks*cases.len()*warm as usize,"measured":count*reps as usize,"max_tokens":cases.iter().map(|x|u64::from(x.2)).sum::<u64>()*(blocks as u64*u64::from(warm)+conditions.len() as u64*u64::from(reps)),"output":c.benchmark.output_directory,"seed":42,"temperature":0})
}
pub fn run(c: &Config, name: &str, cancel: Cancellation) -> Result<PathBuf> {
    ensure!(!cfg!(debug_assertions), "release required");
    ensure!(
        c.inference.max_output_tokens >= cases(name).iter().map(|x| x.2).max().unwrap(),
        "requested cap below fixed workload limit"
    );
    let plan = plan(c, name);
    ensure!(
        c.benchmark.measured_runs <= 5 && c.benchmark.warmup_runs <= 2,
        "bounded pilot only"
    );
    ensure!(
        c.execution.max_calls.is_none()
            && c.execution.session_seconds.is_none()
            && c.execution.session_tokens.is_none(),
        "use ordinary bench for session limits"
    );
    let dir = c
        .benchmark
        .output_directory
        .join(format!("{name}-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&c.benchmark.output_directory)?;
    fs::create_dir(&dir)?;
    let path = dir.join("manifest.json");
    let mut manifest = json!({"plan":plan,"native_llama":true,"architecture":std::env::consts::ARCH,"status":"running","git":git(&["rev-parse","HEAD"]),"dirty":git(&["status","--porcelain"]).map(|s|!s.is_empty()),"source_sha256":source_hash(),"executable_sha256":format!("{:x}",Sha256::digest(fs::read(std::env::current_exe()?)?)),"lock_sha256":fs::read("Cargo.lock").ok().map(|b|format!("{:x}",Sha256::digest(b))),"semantic":aether_retrieval::SEMANTIC,"environment":aether_telemetry::environment("native study".into()),"started":chrono::Utc::now()});
    write_json(&path, &manifest)?;
    eprintln!("{}", dir.display());
    let result = execute(c, name, cancel, &dir);
    manifest["status"] = json!(if result.is_ok() { "complete" } else { "failed" });
    manifest["error"] = json!(result.as_ref().err().map(|e| format!("{e:#}")));
    manifest["finished"] = json!(chrono::Utc::now());
    write_json(&path, &manifest)?;
    result?;
    Ok(dir)
}
fn execute(c: &Config, name: &str, cancel: Cancellation, dir: &std::path::Path) -> Result<()> {
    let mut out = File::create_new(dir.join("requests.jsonl"))?;
    let mut groups = BTreeMap::<String, Group>::new();
    let mut native = None;
    let mut ollama: Option<RuntimeBackend> = None;
    let mut failures = 0;
    let mut parity = BTreeMap::new();
    let mut sequence = 0;
    let mut order = conditions(c, name);
    let cases = cases(name);
    let warm = c.benchmark.warmup_runs;
    let mut schedule = Vec::new();
    let reps = c.benchmark.measured_runs;
    if name == "backend-comparison" {
        // Separate resident blocks. Repeat warm-up after reloading the native model.
        let split = reps.div_ceil(2);
        for (idx, start, end) in [(0, 0, split), (1, 0, reps), (0, split, reps)] {
            if start < end {
                for round in (0..warm).chain(warm + start..warm + end) {
                    schedule.push((round, order[idx].clone()));
                }
            }
        }
    } else {
        for round in 0..warm + reps {
            if round > 0 {
                order.rotate_left(1);
            }
            schedule.extend(order.iter().cloned().map(|pair| (round, pair)));
        }
    }
    let mut blocks = 0;
    for (round, (id, config)) in schedule {
        let mut cfg = config.clone();
        cfg.execution.memory_policy = aether_core::Policy::Reject;
        let local = cfg.inference.backend == "native";
        if !local {
            drop(native.take());
        }
        if local
            && native.is_none()
            && let Some(o) = &ollama
        {
            let start = Instant::now();
            while o.residency().state != "unloaded" {
                ensure!(
                    !cancel.requested() && start.elapsed() < Duration::from_secs(30),
                    "Ollama still resident or unknown, comparison stopped"
                );
                std::thread::sleep(Duration::from_millis(500));
            }
        }
        let slot = if local { &mut native } else { &mut ollama };
        if slot.is_none() {
            if !local {
                let available =
                    aether_telemetry::environment(String::new()).available_physical_bytes;
                ensure!(
                    available.saturating_sub(
                        cfg.execution
                            .minimum_available_memory_mib
                            .saturating_mul(1048576)
                    ) >= 3072 * 1048576,
                    "insufficient headroom for comparison with an additional resident runner"
                );
            }
            blocks += 1;
            let mut b = RuntimeBackend::new(&cfg)?;
            let meta = b.discover_until(
                Instant::now() + Duration::from_secs(cfg.runtime.request_timeout_seconds),
                cancel.clone(),
            )?;
            write_json(
                &dir.join(format!("{}-{blocks}.json", cfg.inference.backend)),
                &meta,
            )?;
            *slot = Some(b);
        }
        let b = slot.as_mut().unwrap();
        for (case, prompt, limit, expected) in &cases {
            ensure!(!cancel.requested(), "study cancelled");
            cfg.inference.max_output_tokens = *limit;
            if *case == "scope" {
                cfg.native.reuse_scope = "synthetic-B".into()
            }
            if local {
                b.configure(&cfg)?
            }
            let system = matches!(*case, "system" | "scope").then_some("Answer briefly.");
            let q = Request::new(&cfg.inference, prompt, system);
            let record =
                measure_controlled(&cfg, b, &q, cancel.clone(), &mut |_| Ok(()), |_| Ok(()))?;
            let r = record.response.as_ref();
            let pass = r.and_then(|v| expected.map(|s| v.text.trim() == s));
            let success =
                record.error.is_none() && record.resources.sampling_error.is_none() && r.is_some();
            let row = json!({"block":blocks,"order":sequence,"condition":id,"round":round,"warmup":round<warm,"case":case,"logical_sha256":fingerprint(&(system,prompt))?,"output_sha256":r.map(|v|format!("{:x}",Sha256::digest(v.text.as_bytes()))),"correct":pass,"record":record});
            line(&mut out, &row)?;
            sequence += 1;
            if name == "native-cache"
                && let Some(first) = parity.insert((round, *case), row["output_sha256"].clone())
            {
                ensure!(
                    success && first == row["output_sha256"],
                    "cache output mismatch at {case}"
                );
            }
            if !success {
                failures += 1;
            }
            if round >= warm {
                groups.entry(format!("{id}/{case}")).or_default().add(
                    r.zip(record.metrics.as_ref()).filter(|_| success),
                    &record.resources,
                    pass,
                );
            }
            ensure!(
                !record.execution.admission.denied,
                "memory admission denied"
            );
        }
    }
    let t = Instant::now();
    drop(native);
    write_json(
        &dir.join("teardown.json"),
        &json!({"native_drop_ns":t.elapsed().as_nanos()}),
    )?;
    write_json(
        &dir.join("summary.json"),
        &groups
            .into_iter()
            .map(|(k, g)| (k, g.summary()))
            .collect::<BTreeMap<_, _>>(),
    )?;
    ensure!(failures == 0, "{failures} unsuccessful requests");
    Ok(())
}

#[test]
fn bounded_plan() {
    let (c, _) = Config::load(None, |_| None, &[], false).unwrap();
    for (name, count) in [
        ("native-context", 3),
        ("native-threads", 14),
        ("native-batch", 4),
        ("native-cache", 18),
        ("backend-comparison", 10),
    ] {
        let p = plan(&c, name);
        assert_eq!(
            p["warmups"],
            if name == "backend-comparison" {
                15
            } else {
                count
            }
        );
        assert_eq!(p["measured"], count * 3);
        for (_, cfg) in conditions(&c, name) {
            cfg.validate().unwrap();
        }
    }
}
