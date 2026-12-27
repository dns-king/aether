use super::*;
use aether_inference::{Model, Timings};
use std::io;

struct FailingWriter {
    file: File,
    remaining: usize,
}
impl Write for FailingWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.remaining == 0 {
            return Err(io::Error::other("simulated sample stream failure"));
        }
        self.remaining -= 1;
        self.file.write_all(buf)?;
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

struct Fixture {
    calls: usize,
    fail_chat: bool,
}
impl Backend for Fixture {
    fn health_check(&self) -> Result<String> {
        unreachable!()
    }
    fn list_models(&self) -> Result<Vec<Model>> {
        unreachable!()
    }
    fn backend_metadata(&mut self) -> Result<Metadata> {
        unreachable!()
    }
    fn residency(&self) -> Residency {
        Residency {
            state: "resident",
            size_vram_bytes: Some(0),
            observation_error: None,
            digest_conflict: None,
        }
    }
    fn generate(&mut self, req: &Request<'_>) -> Result<Response> {
        self.calls += 1;
        anyhow::ensure!(!self.fail_chat, "simulated chat failure");
        Ok(Response {
            request_id: req.id.clone(),
            model: req.settings.model.clone(),
            text: "227".into(),
            done: true,
            done_reason: Some("stop".into()),
            timings: Timings {
                eval_count: Some(3),
                eval_duration_ns: Some(500_000_000),
                ..Default::default()
            },
            client_wall_ns: 700_000_000,
            backend_version: "test".into(),
        })
    }
}

fn failure(remaining: usize, fail_chat: bool, runs: u32) -> (Value, Vec<Value>) {
    let out = tempfile::tempdir().unwrap();
    let (mut c, _) = Config::load(None, |_| None, &[], false).unwrap();
    c.benchmark.output_directory = out.path().into();
    c.benchmark.warmup_runs = 0;
    c.benchmark.measured_runs = runs;
    c.telemetry.sampling_interval_ms = 60000;
    let mut fixture = Fixture {
        calls: 0,
        fail_chat,
    };
    let meta = Metadata {
        version: "test".into(),
        model: Model {
            name: c.inference.model.clone(),
            digest: Some("fixed".into()),
            remote_reported: false,
            family: None,
            quantization_level: None,
            parameter_size: None,
            stored_bytes: None,
        },
    };
    let tasks: Value = serde_json::from_str(crate::BASELINE).unwrap();
    let plan = Plan::new(&c, &json!([tasks[0]]).to_string(), false).unwrap();
    let result = run_with_samples(&c, &mut fixture, &meta, &plan, |path| {
        Ok(FailingWriter {
            file: File::create_new(path)?,
            remaining,
        })
    });
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("sample stream failure")
    );
    let dir = fs::read_dir(out.path())
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let read = |name: &str| fs::read_to_string(dir.join(name)).unwrap();
    let manifest: Value = serde_json::from_str(&read("manifest.json")).unwrap();
    let summary: Value = serde_json::from_str(&read("summary.json")).unwrap();
    let rows: Vec<Value> = read("requests.jsonl")
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(read("resource-samples.jsonl").lines().count(), remaining);
    assert_eq!(fixture.calls, rows.len());
    assert_eq!(manifest["attempted"], rows.len());
    assert_eq!(summary["status"], "incomplete");
    assert_eq!(manifest["status"], "incomplete");
    assert!(manifest["pending"].is_null());
    assert!(manifest["end_utc"].is_string());
    assert_eq!(summary["stop_reason"], manifest["stop_reason"]);
    assert_eq!(summary["stop_reason"]["kind"], "sampling_error");
    assert!(read("summary.md").contains("Resource sampling failed"));
    (summary, rows)
}

#[test]
fn initial_write_failure_prevents_chat() {
    let (summary, rows) = failure(0, false, 2);
    assert!(rows.is_empty());
    assert_eq!(summary["measured"]["attempted"], 0);
    assert_eq!(summary["stop_reason"]["phase"], "before");
}

#[test]
fn final_write_failure_preserves_result_and_stops_even_on_last_request() {
    for runs in [1, 2] {
        let (s, rows) = failure(1, false, runs);
        assert_eq!(rows.len(), 1);
        let record = &rows[0]["record"];
        assert_eq!(s["stop_reason"]["request_id"], record["request_id"]);
        assert_eq!(s["stop_reason"]["phase"], "after");
        assert_eq!(record["response"]["text"], "227");
        assert_eq!(record["metrics"]["generation_tokens_per_second"], 6.);
        assert_eq!(record["resources"]["sample_count"], 1);
        assert!(record["resources"]["sampling_error"].is_string());
        assert_eq!(s["measured"]["correct"], 1);
        assert_eq!(s["measured"]["successful"], 1);
        for group in s["groups"].as_array().unwrap() {
            assert_eq!(group["metrics"]["client_seconds"]["n"], 1);
            assert!(group["metrics"]["sampled_peak_aether_working_set_bytes"].is_null());
        }
    }
}

#[test]
fn simultaneous_errors_keep_both_diagnostics() {
    let (s, rows) = failure(1, true, 2);
    assert_eq!(rows.len(), 1);
    assert_eq!(s["failed_sequences"], json!([0]));
    assert_eq!(rows[0]["record"]["error"], "simulated chat failure");
    assert_eq!(
        rows[0]["record"]["resources"]["sampling_error"],
        "simulated sample stream failure"
    );
}
