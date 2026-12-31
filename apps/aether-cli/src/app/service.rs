use super::*;
use crate::{bench::policy::suite, retrieve::Local};
use aether_inference::{Admission, Kind, State};
use aether_retrieval as ir;
use anyhow::{Context, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
mod catalog;
pub use catalog::*;
#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Task {
    pub prompt: String,
    pub deterministic_only: bool,
    pub verified: bool,
    pub max_tokens: Option<u32>,
    pub index: Option<String>,
    pub mode: Option<String>,
    pub policy: Option<String>,
    pub recovery: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pair {
    pub baseline: String,
    pub candidate: String,
}
pub enum Operation {
    Task(String, Task),
    Verify(ex::verification::Candidate),
    Inspect(String),
    Compare(Pair),
}
#[derive(Serialize)]
pub struct Reply {
    pub status: String,
    pub data: Value,
}
impl Reply {
    pub fn new(status: &str, data: Value) -> Self {
        Self {
            status: status.into(),
            data,
        }
    }
    pub fn done(data: Value) -> Self {
        Self::new("completed", data)
    }
}
pub struct App {
    pub c: Config,
    pub local: Local,
    pub policy: Option<PathBuf>,
    pub blocked: AtomicBool,
    pub demo: tempfile::TempDir,
}
pub type Emit<'a> = dyn Fn(&str, Value) + 'a;
impl App {
    pub fn new(c: Config, local: Local, policy: Option<PathBuf>) -> Result<Self> {
        c.validate()?;
        let demo = tempfile::tempdir()?;
        let root = demo.path().join("documents");
        fs::create_dir(&root)?;
        for (name, body) in [
            ("radio", "Aria T0 uses port 310. Aria T0A uses port 827."),
            (
                "relay",
                "Relay B sends packets to Aria T0. The relay uses port 612.",
            ),
            (
                "sensor",
                "The solar sensor reports temperature in degrees Celsius.",
            ),
        ] {
            fs::write(root.join(format!("{name}.txt")), body)?;
        }
        ir::Build {
            root: &root,
            path: &demo.path().join("example.sqlite"),
            corpus: "example",
            settings: Default::default(),
            provider: None,
            dry: false,
            rebuild: false,
        }
        .run(|| Ok(()))?;
        Ok(Self {
            c,
            local,
            policy,
            blocked: AtomicBool::new(false),
            demo,
        })
    }
    pub fn perform(
        &self,
        op: Operation,
        cancel: &Cancellation,
        end: Instant,
        emit: &Emit<'_>,
    ) -> Result<Reply> {
        let c = &self.c;
        let (decision, _) =
            aether_telemetry::monitored_with_snapshot(c, |_| Ok(()), |s| Admission::assess(c, s))?;
        emit("admission", json!(decision));
        if decision.denied {
            return Ok(Reply::new("resource_denied", json!(decision)));
        }
        match op {
            Operation::Verify(v) => {
                let r = ex::verification::verify(&v)?;
                emit("verification", json!(r.outcome));
                Ok(Reply::new(
                    if r.accepted.is_some() {
                        "completed"
                    } else {
                        "verification_rejected"
                    },
                    json!(r),
                ))
            }
            Operation::Compare(p) => Ok(Reply::done(suite::compare(
                &self.run_dir(&p.baseline)?,
                &self.run_dir(&p.candidate)?,
            )?)),
            Operation::Inspect(id) => self.summary(&id),
            Operation::Task(action, t) => self.task(&action, t, cancel, end, emit),
        }
    }
    fn task(
        &self,
        action: &str,
        t: Task,
        cancel: &Cancellation,
        end: Instant,
        emit: &Emit<'_>,
    ) -> Result<Reply> {
        let start = Instant::now();
        let mut c = self.c.clone();
        c.execution.stream = true;
        if let Some(n) = t.max_tokens {
            ensure!((1..=c.inference.max_output_tokens).contains(&n));
            c.inference.max_output_tokens = n;
        }
        let c = &c;
        let q = ex::TaskRequest {
            input: &t.prompt,
            structured: false,
            deterministic_only: t.deterministic_only,
        };
        if matches!(action, "route" | "plan") {
            let d = ex::route(q, c);
            let ns = start.elapsed().as_nanos();
            emit("routing", json!(d.policy));
            if !d.accepted() {
                return Ok(Reply::new(
                    "rejected",
                    json!({"decision":d,"routing_ns":ns}),
                ));
            }
            let mut data = json!({"decision":d,"routing_ns":ns});
            if action == "plan" {
                let g = ex::Graph::build(&d)?;
                data["schedule"] = json!(g.validate(c, &d)?);
                data["graph"] = json!(g);
                emit("graph", json!(g.nodes.len()));
            }
            return Ok(Reply::done(data));
        }
        let mut generations = vec![];
        let mut infer = |prompt: &str, limit: Instant| {
            ensure!(
                !self.blocked.load(Ordering::Acquire)
                    && !cancel.requested()
                    && Instant::now() < end,
                "inference unavailable"
            );
            let external = c.inference.backend == "ollama";
            let mut started = false;
            let g = generate(c, prompt, end.min(limit), cancel, &mut |e| {
                match e.kind {
                    Kind::RequestStarted => {
                        started = true;
                        emit("generation", Value::Null)
                    }
                    Kind::ContentDelta { content } => emit("fragment", json!(content)),
                    _ => (),
                }
                Ok(())
            });
            if external
                && started
                && g.as_ref().map_or(true, |v| {
                    matches!(v.state, State::Cancelled | State::TimedOut | State::Failed)
                })
            {
                self.blocked.store(true, Ordering::Release)
            }
            let g = g?;
            let d = &g.diagnostics;
            let tm = &d["timings"];
            generations.push(json!({"state":g.state,"attempted":g.attempted,"prompt_tokens":tm["prompt_eval_count"],"generated_tokens":g.tokens,"reused":tm["native"]["reused"],"logical":tm["native"]["logical_tokens"],"prompt_ns":tm["prompt_eval_duration_ns"],"generation_ns":tm["eval_duration_ns"],"tokens_per_second":aether_telemetry::rate(g.tokens,tm["eval_duration_ns"].as_u64()),"first_visible_ns":d["execution"]["latency"]["first_visible_ns"],"peak_bytes":g.resources.sampled_peak_aether_working_set_bytes,"admission":d["execution"]["admission"]}));
            Ok(g)
        };
        if action == "infer" {
            let g = infer(&t.prompt, end)?;
            return Ok(Reply {
                status: json!(g.state).as_str().unwrap().into(),
                data: json!({"output":g.text,"generations":generations}),
            });
        }
        let mut candidates = vec![];
        let result = if matches!(action, "ask" | "search") {
            let name = t.index.as_deref().unwrap_or("example");
            let path = if name == "example" {
                self.demo.path().join("example.sqlite")
            } else {
                checked(&self.local.dir, &format!("{name}.sqlite"))?
            };
            let mode = t
                .mode
                .as_deref()
                .unwrap_or("lexical")
                .parse::<ir::Mode>()
                .map_err(anyhow::Error::msg)?;
            let provider = self.local.provider(mode.dense())?;
            let index = ir::Index::open(&path, provider.as_deref())?;
            let policy = t.policy.as_deref().unwrap_or("legacy");
            let (context, frozen) = if policy == "learned" {
                ensure!(mode == ir::Mode::Lexical);
                let model = aether_policy::Artifact::load(
                    self.policy.as_deref().context("no policy")?,
                    &ir::policy::identity(),
                )?;
                (
                    None,
                    Some(ir::policy::Frozen {
                        model,
                        shadow: false,
                    }),
                )
            } else {
                (
                    Some(ir::context::Options {
                        policy: serde_json::from_value(json!(policy))?,
                        ..Default::default()
                    }),
                    None,
                )
            };
            let req = ex::Retrieval {
                index: &index,
                mode,
                provider: provider.as_deref(),
                context,
                frozen,
                limits: Default::default(),
                memory: None,
                ask: action == "ask",
            };
            let r = if t.verified {
                ex::coordinated(
                    q,
                    c,
                    cancel,
                    &mut infer,
                    Some(&req),
                    start,
                    ex::agents::Options {
                        expand: t.recovery,
                        regenerate: false,
                        project: false,
                    },
                )
            } else {
                req.run(&t.prompt, c, cancel, &mut infer, start)
            };
            for h in &r.trace.ranking {
                let ch = &index.chunks[h.index];
                candidates.push(json!({"rank":h.rank,"score":h.score,"id":ch.id,"source":Path::new(&ch.path).file_name().and_then(|s|s.to_str()),"components":h.components}))
            }
            if !candidates.is_empty() {
                emit("retrieval", json!(candidates.len()))
            }
            r
        } else {
            execute(q, c, cancel, &mut infer, t.verified)
        };
        let tr = &result.trace;
        emit("routing", json!(tr.decision.policy));
        if !tr.steps.is_empty() {
            emit("graph", json!(tr.steps.len()))
        }
        if let Some(time) = &tr.retrieval
            && time.evidence_ns > 0
        {
            emit("selection", json!(time.evidence_ns))
        }
        if tr.verification.is_some() {
            emit("verification", Value::Null)
        }
        let mut data = json!({"trace":tr,"output":result.output,"candidates":candidates,"generations":generations});
        if let Some(ev) = data
            .pointer_mut("/output/evidence")
            .and_then(Value::as_array_mut)
        {
            for item in ev {
                let p = &mut item["chunk"]["path"];
                if let Some(s) = p.as_str() {
                    *p = json!(Path::new(s).file_name().and_then(|s| s.to_str()));
                }
            }
        }
        if let Some(decisions) = data
            .pointer_mut("/output/context/decisions")
            .and_then(Value::as_array_mut)
        {
            for dec in decisions {
                if let Some(s) = dec["document"].as_str() {
                    dec["document"] = json!(Path::new(s).file_name().and_then(|p| p.to_str()))
                }
            }
        }
        let status = if data.pointer("/output/verification/disposition") == Some(&json!("Reject")) {
            "verification_rejected".into()
        } else if self.blocked.load(Ordering::Acquire)
            && generations.is_empty()
            && tr.decision.expected_calls > 0
        {
            "unavailable".into()
        } else {
            json!(result.status).as_str().unwrap().to_owned()
        };
        Ok(Reply { status, data })
    }
}
