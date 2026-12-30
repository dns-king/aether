use super::*;
use aether_core::{Config, Policy};
use anyhow::ensure;
use std::time::{Duration, Instant};

#[derive(Clone)]
pub struct Cancellation(std::sync::Arc<tokio::sync::watch::Sender<bool>>);
impl Default for Cancellation {
    fn default() -> Self {
        Self(std::sync::Arc::new(tokio::sync::watch::channel(false).0))
    }
}
impl Cancellation {
    pub fn cancel(&self) {
        self.0.send_replace(true);
    }
    pub fn requested(&self) -> bool {
        *self.0.borrow()
    }
    pub(crate) async fn cancelled(&self) {
        let mut rx = self.0.subscribe();
        let _ = rx.wait_for(|v| *v).await;
    }
}
#[derive(Serialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Pending,
    Admitted,
    Running,
    Streaming,
    Completed,
    Truncated,
    Cancelled,
    TimedOut,
    Rejected,
    Failed,
}

#[derive(Default, Serialize, Debug)]
pub struct Latency {
    pub first_data_ns: Option<u64>,
    pub first_record_ns: Option<u64>,
    pub first_visible_ns: Option<u64>,
    pub last_visible_ns: Option<u64>,
    pub delivery_ns: Option<u64>,
    pub terminal_ns: Option<u64>,
    pub processing_ns: Option<u64>,
    pub content_events: Option<u64>,
    pub max_event_gap_ns: Option<u64>,
}
#[derive(Serialize, Debug)]
pub struct Event<'a> {
    pub request_id: &'a str,
    pub sequence: u64,
    pub elapsed_ns: u64,
    #[serde(flatten)]
    pub kind: Kind<'a>,
}
#[derive(Serialize, Debug)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Kind<'a> {
    RequestStarted,
    ResponseStarted,
    ContentDelta {
        content: &'a str,
    },
    Terminal {
        state: State,
        error: Option<&'a str>,
        latency: &'a Latency,
        timings: Option<&'a Timings>,
        done_reason: Option<&'a str>,
        budget: &'a Usage,
    },
}
pub type Consumer<'a> = dyn FnMut(Event<'_>) -> Result<()> + 'a;
struct Events<'a> {
    id: &'a str,
    sequence: u64,
    origin: Instant,
    sink: &'a mut Consumer<'a>,
}
fn nanos(d: Duration) -> u64 {
    d.as_nanos().try_into().unwrap_or(u64::MAX)
}
impl Events<'_> {
    fn emit(&mut self, kind: Kind<'_>) -> Result<()> {
        let sequence = self.sequence;
        self.sequence += 1;
        (self.sink)(Event {
            request_id: self.id,
            sequence,
            elapsed_ns: nanos(self.origin.elapsed()),
            kind,
        })
    }
}
pub struct Delivery<'a> {
    pub stream: bool,
    pub(crate) cancel: Cancellation,
    pub(crate) deadline: Instant,
    pub(crate) start: Instant,
    events: Events<'a>,
    pub(crate) latency: Latency,
    pub(crate) text: String,
    state: State,
}
impl<'a> Delivery<'a> {
    pub(crate) fn new(
        id: &'a str,
        stream: bool,
        cancel: Cancellation,
        deadline: Instant,
        sink: &'a mut Consumer<'a>,
    ) -> Self {
        let origin = Instant::now();
        Self {
            stream,
            cancel,
            deadline,
            start: origin,
            events: Events {
                id,
                sequence: 0,
                origin,
                sink,
            },
            latency: Latency {
                content_events: stream.then_some(0),
                ..Default::default()
            },
            text: String::new(),
            state: State::Pending,
        }
    }
    pub fn check(&self) -> Result<()> {
        ensure!(!self.cancel.requested(), "cancelled");
        ensure!(Instant::now() < self.deadline, "request timeout");
        Ok(())
    }
    pub(crate) fn elapsed(&self) -> u64 {
        nanos(self.start.elapsed())
    }
    pub fn data(&mut self) -> Result<()> {
        if self.latency.first_data_ns.is_none() {
            self.latency.first_data_ns = Some(self.elapsed());
            self.events.emit(Kind::ResponseStarted)?;
        }
        Ok(())
    }
    pub fn content(&mut self, s: &str) -> Result<()> {
        if s.is_empty() {
            return Ok(());
        }
        self.check()?;
        ensure!(
            self.text.len() + s.len() <= 16 * 1024 * 1024,
            "answer too large"
        );
        self.text.push_str(s);
        self.state = State::Streaming;
        let now = self.elapsed();
        let t = &mut self.latency;
        if let Some(last) = t.last_visible_ns.replace(now) {
            t.max_event_gap_ns = t.max_event_gap_ns.max(Some(now - last));
        }
        t.delivery_ns = Some(now - *t.first_visible_ns.get_or_insert(now));
        *t.content_events.get_or_insert(0) += 1;
        self.events.emit(Kind::ContentDelta { content: s })?;
        self.check()
    }
}

#[derive(Debug, Default, Serialize)]
pub struct Snapshot {
    pub available_bytes: Option<u64>,
    pub working_set_bytes: Option<u64>,
    pub attribution: &'static str,
}
#[derive(Debug, Serialize)]
pub struct Admission {
    pub snapshot: Snapshot,
    pub warnings: Vec<&'static str>,
    pub denied: bool,
    pub overhead_ns: u64,
}
impl Admission {
    pub fn assess(c: &Config, s: Snapshot) -> Self {
        let e = &c.execution;
        let mut warnings = vec![];
        let mut critical = false;
        match s.available_bytes {
            None => {
                warnings.push("unknown_available_memory");
                critical = true;
            }
            Some(n) if n < e.minimum_available_memory_mib * 1048576 => {
                warnings.push("below_minimum");
                critical = true;
            }
            Some(n) if n < e.warning_available_memory_mib * 1048576 => {
                warnings.push("low_headroom")
            }
            _ => (),
        }
        if s.working_set_bytes
            .is_some_and(|v| v > u64::from(c.runtime.memory_budget_mib) * 1048576)
        {
            warnings.push("working_set_over_budget");
            critical = true;
        }
        if s.working_set_bytes.is_none() || s.attribution != "complete" {
            warnings.push("uncertain_attribution");
        }
        Self {
            snapshot: s,
            warnings,
            denied: critical && e.memory_policy == Policy::Reject,
            overhead_ns: 0,
        }
    }
}
#[derive(Debug, Default, Clone, Serialize)]
pub struct Usage {
    pub admitted: u64,
    pub attempted: u64,
    pub completed: u64,
    pub rejected: u64,
    pub cancelled: u64,
    pub timed_out: u64,
    pub inconsistent_usage_calls: u64,
    pub reported_tokens: u64,
    pub unknown_usage_calls: u64,
    pub remaining_tokens: u64,
    pub remaining_calls: u64,
    pub elapsed_ns: u64,
}
#[derive(Serialize, Debug)]
pub struct Execution {
    pub state: State,
    pub attempted: bool,
    pub admission: Admission,
    pub budget: Usage,
    pub latency: Latency,
    pub partial_text: Option<String>,
    pub transport_success: bool,
}
pub struct Outcome {
    pub before: Residency,
    pub attempt_seconds: f64,
    pub execution: Execution,
    pub response: Option<Response>,
    pub error: Option<String>,
    pub after: Residency,
}

type AdmissionSink = dyn FnMut(&str, &Residency, Option<&Admission>, State) -> Result<()> + Send;

/// Exclusive mutable borrowing is the generation slot. No queue or detached worker.
pub struct InferenceEngine<'a, B> {
    backend: &'a mut B,
    journal: Option<Box<AdmissionSink>>,
    config: &'a Config,
    started: Instant,
    until: Option<Instant>,
    pub(crate) usage: Usage,
}
impl<'a, B: Backend> InferenceEngine<'a, B> {
    pub fn new(
        backend: &'a mut B,
        c: &'a Config,
        planned_calls: u64,
        planned_tokens: u64,
    ) -> Result<Self> {
        c.validate()?;
        let started = Instant::now();
        let e = &c.execution;
        let until = e.session_seconds.map(|s| started + Duration::from_secs(s));
        let usage = Usage {
            remaining_calls: e.max_calls.map(u64::from).unwrap_or(planned_calls),
            remaining_tokens: e.session_tokens.unwrap_or(planned_tokens),
            ..Default::default()
        };
        Ok(Self {
            backend,
            journal: None,
            config: c,
            started,
            until,
            usage,
        })
    }
    /// Journal decisions synchronously. A write error must prevent dispatch.
    pub fn set_admission_sink(
        &mut self,
        sink: impl FnMut(&str, &Residency, Option<&Admission>, State) -> Result<()> + Send + 'static,
    ) {
        self.journal = Some(Box::new(sink));
    }
    pub fn usage(&self) -> &Usage {
        &self.usage
    }

    fn validate(&self, q: &Request<'_>, a: &Admission) -> Result<()> {
        let i = &self.config.inference;
        ensure!(!a.denied, "memory admission denied");
        ensure!(self.usage.remaining_calls > 0, "session call limit reached");
        ensure!(
            u64::from(q.settings.max_output_tokens) <= self.usage.remaining_tokens,
            "remaining token allowance exceeded"
        );
        ensure!(
            q.settings.max_output_tokens <= i.max_output_tokens
                && q.settings.context_length <= i.context_length,
            "request budget exceeded"
        );
        ensure!(
            q.settings.backend == i.backend
                && q.settings.model == i.model
                && q.settings.base_url == i.base_url
                && !q.prompt.trim().is_empty(),
            "model mismatch or empty prompt"
        );
        let mut cfg = self.config.clone();
        cfg.inference = q.settings.clone();
        cfg.validate()
    }
    pub fn execute(
        &mut self,
        q: &Request<'_>,
        stream: bool,
        snapshot: Snapshot,
        cancel: Cancellation,
        sink: &mut Consumer<'_>,
    ) -> Result<Outcome> {
        self.execute_until(
            q,
            stream,
            snapshot,
            cancel,
            sink,
            Instant::now() + Duration::from_secs(self.config.runtime.request_timeout_seconds),
        )
    }
    pub fn execute_until(
        &mut self,
        q: &Request<'_>,
        stream: bool,
        snapshot: Snapshot,
        cancel: Cancellation,
        sink: &mut Consumer<'_>,
        limit: Instant,
    ) -> Result<Outcome> {
        let begin = Instant::now();
        let end =
            limit.min(begin + Duration::from_secs(self.config.runtime.request_timeout_seconds));
        let deadline = self.until.unwrap_or(end).min(end);
        let mut forward = |event: Event<'_>| sink(event);
        let mut io = Delivery::new(&q.id, stream, cancel, deadline, &mut forward);
        io.events
            .emit(Kind::RequestStarted)
            .inspect_err(|_| self.backend.invalidate())?;
        let before = self.backend.residency_until(deadline, &io.cancel);
        if let Some(ref conflict) = before.digest_conflict {
            self.usage.rejected += 1;
            if let Some(write) = &mut self.journal {
                write(&q.id, &before, None, State::Rejected)?;
            }
            let error = conflict.to_string();
            io.events.emit(Kind::Terminal {
                state: State::Rejected,
                error: Some(&error),
                latency: &io.latency,
                timings: None,
                done_reason: None,
                budget: &self.usage,
            })?;
            return Err(conflict.clone().into());
        }
        let mut admission = Admission::assess(self.config, snapshot);
        let validation = self.validate(q, &admission);
        admission.overhead_ns = nanos(begin.elapsed());
        let reserve = u64::from(q.settings.max_output_tokens);
        let mut attempted = false;
        let mut attempt_seconds = 0.;
        let mut response = None;
        let mut after = Residency {
            state: "unknown",
            size_vram_bytes: None,
            observation_error: Some("skipped".into()),
            digest_conflict: None,
        };
        let mut error = None;
        let u = &mut self.usage;
        if let Some(write) = &mut self.journal {
            let decision = if io.cancel.requested() {
                State::Cancelled
            } else if Instant::now() >= deadline {
                State::TimedOut
            } else if validation.is_err() {
                State::Rejected
            } else {
                State::Admitted
            };
            write(&q.id, &before, Some(&admission), decision)?;
        }
        // Persistence also consumes the request's time allowance.
        if let Err(e) = io.check() {
            io.state = if io.cancel.requested() {
                State::Cancelled
            } else {
                State::TimedOut
            };
            error = Some(e.to_string());
        } else if let Err(e) = validation {
            u.rejected += 1;
            io.state = State::Rejected;
            error = Some(e.to_string());
        } else {
            io.state = State::Admitted;
            u.admitted += 1;
            u.remaining_calls -= 1;
            u.remaining_tokens -= reserve;
            io.state = State::Running;
            attempted = true;
            u.attempted += 1;
            let dispatch = Instant::now();
            let result = self.backend.controlled(q, &mut io);
            attempt_seconds = dispatch.elapsed().as_secs_f64();
            io.latency.processing_ns = Some(io.elapsed());
            match result {
                Ok(r) => {
                    if !r.done {
                        error = Some("incomplete generation (done=false)".into());
                    }
                    response = Some(r);
                }
                Err(e) => error = Some(format!("{e:#}")),
            }
            let cancelled = io.cancel.requested();
            let timeout = Instant::now() >= deadline
                || error
                    .as_deref()
                    .is_some_and(|s| s.starts_with("request timeout"));
            if !cancelled && !timeout {
                after = self.backend.residency_until(deadline, &io.cancel);
                if let Some(conflict) = &after.digest_conflict {
                    error = Some(
                        error.map_or_else(|| conflict.to_string(), |s| format!("{s}. {conflict}")),
                    );
                }
            }
            let valid = response
                .as_ref()
                .filter(|r| r.done && after.digest_conflict.is_none());
            if let Some(n) = valid.and_then(|r| r.timings.eval_count) {
                if n <= reserve {
                    u.remaining_tokens += reserve - n;
                } else {
                    // Impossible usage cannot justify a refund. Preserve historical observations.
                    u.inconsistent_usage_calls += 1;
                    u.remaining_tokens = 0;
                    error = Some("backend exceeded requested output limit".into());
                }
                if let Some(total) = u.reported_tokens.checked_add(n) {
                    u.reported_tokens = total;
                } else {
                    error = Some("usage overflow".into());
                    u.remaining_tokens = 0;
                }
            } else {
                u.unknown_usage_calls += 1;
            }
            io.state = if cancelled || io.cancel.requested() {
                error = Some("cancelled".into());
                State::Cancelled
            } else if timeout || Instant::now() >= deadline {
                error = Some("request timeout".into());
                State::TimedOut
            } else if error.is_some() {
                State::Failed
            } else {
                u.completed += 1;
                if valid.is_some_and(|r| {
                    r.done_reason.as_deref() == Some("length")
                        || (r.done_reason.is_none() && r.timings.eval_count == Some(reserve))
                }) {
                    State::Truncated
                } else {
                    State::Completed
                }
            };
        }
        u.cancelled += u64::from(io.state == State::Cancelled);
        u.timed_out += u64::from(io.state == State::TimedOut);
        u.elapsed_ns = nanos(self.started.elapsed());
        if !matches!(io.state, State::Completed | State::Truncated) {
            self.backend.invalidate();
        }
        io.events
            .emit(Kind::Terminal {
                state: io.state,
                error: error.as_deref(),
                latency: &io.latency,
                timings: response.as_ref().map(|r| &r.timings),
                done_reason: response.as_ref().and_then(|r| r.done_reason.as_deref()),
                budget: u,
            })
            .inspect_err(|_| self.backend.invalidate())?;
        let execution = Execution {
            state: io.state,
            admission,
            budget: u.clone(),
            attempted,
            latency: io.latency,
            partial_text: (!io.text.is_empty()).then_some(io.text),
            transport_success: response.is_some(),
        };
        Ok(Outcome {
            attempt_seconds,
            before,
            execution,
            response,
            error,
            after,
        })
    }
}

#[test]
fn resource_policies() {
    let mut c = Config::load(None, |_| None, &[], false).unwrap().0;
    let check = |c: &Config, available: Option<u64>, used: u64| {
        Admission::assess(
            c,
            Snapshot {
                available_bytes: available.map(|n| n << 20),
                working_set_bytes: Some(used << 20),
                attribution: "partial",
            },
        )
    };
    assert!(!check(&c, Some(1), 9000).denied);
    c.execution.memory_policy = Policy::Warn;
    let w = check(&c, Some(1500), 9000);
    assert!(!w.denied);
    assert_eq!(
        w.warnings,
        [
            "low_headroom",
            "working_set_over_budget",
            "uncertain_attribution"
        ]
    );
    c.execution.memory_policy = Policy::Reject;
    assert!(!check(&c, Some(3000), 1).denied);
    assert!(!check(&c, Some(1024), 1).denied);
    assert!(check(&c, Some(1023), 1).denied);
    assert!(check(&c, None, 1).denied);
    assert!(check(&c, Some(4096), 8193).denied);
}
