mod connections;
use super::*;
use app::service::*;
use axum::{
    Json, Router,
    body::to_bytes,
    extract::{Request as Http, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::Value;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, atomic::Ordering, mpsc},
    time::{Duration, Instant},
};
use uuid::Uuid;
type Job = Arc<Mutex<Record>>;
struct Record {
    id: String,
    cancel: Cancellation,
    start: Instant,
    deadline: Instant,
    events: VecDeque<Value>,
    seq: u64,
    result: Option<Reply>,
}
impl Record {
    fn event(&mut self, name: &str, data: Value) {
        self.seq += 1;
        if self.events.len() == 96 {
            self.events.pop_front();
        }
        let data = if data.to_string().len() > 4096 {
            Value::Null
        } else {
            data
        };
        self.events.push_back(json!({"sequence":self.seq,"kind":name,"ns":self.start.elapsed().as_nanos(),"data":data}));
    }
    fn finish(&mut self, mut r: Reply) {
        if self.result.is_some() {
            return;
        }
        if Instant::now() >= self.deadline {
            r = Reply::new("timed_out", Value::Null)
        } else if self.cancel.requested() {
            r = Reply::new("cancelled", Value::Null)
        }
        if r.data.to_string().len() > 1024 * 1024 {
            r = Reply::new("output_limit", Value::Null)
        }
        self.event("terminal", json!(r.status));
        self.result = Some(r)
    }
}
struct Hub {
    app: App,
    host: String,
    key: String,
    tx: mpsc::SyncSender<(Job, Operation)>,
    jobs: Mutex<VecDeque<Job>>,
    models: Mutex<Value>,
    system: Mutex<Value>,
    stop: Cancellation,
}
fn worker(h: Arc<Hub>, rx: mpsc::Receiver<(Job, Operation)>) {
    while !h.stop.requested() {
        let Ok((job, op)) = rx.recv_timeout(Duration::from_millis(100)) else {
            continue;
        };
        let (cancel, end) = {
            let mut r = job.lock().unwrap();
            if r.result.is_some() {
                continue;
            }
            r.event("dequeued", Value::Null);
            (r.cancel.clone(), r.deadline)
        };
        let result = if cancel.requested() || Instant::now() >= end {
            Reply::new("cancelled", Value::Null)
        } else {
            let emit = |name: &str, value: Value| job.lock().unwrap().event(name, value);
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                h.app.perform(op, &cancel, end, &emit)
            })) {
                Ok(Ok(r)) => r,
                Ok(Err(_)) => Reply::new(
                    "failed",
                    json!({"error":"Operation failed. Check the input, local assets, backend or run compatibility."}),
                ),
                Err(_) => {
                    h.app.blocked.store(true, Ordering::Release);
                    Reply::new("failed", Value::Null)
                }
            }
        };
        job.lock().unwrap().finish(result);
    }
}
fn monitor(h: Arc<Hub>) {
    let mut cfg = h.app.c.clone();
    cfg.runtime.request_timeout_seconds = 2;
    let env = aether_telemetry::environment(String::new());
    let mut ticks = 0u64;
    while !h.stop.requested() {
        if ticks.is_multiple_of(30) {
            let _ = aether_telemetry::monitored_with_snapshot(
                &cfg,
                |s| {
                    let model: Option<u64> = (!s.ollama_candidates.is_empty()).then(|| {
                        s.ollama_candidates
                            .iter()
                            .map(|p| p.working_set_bytes)
                            .sum()
                    });
                    *h.system.lock().unwrap() = json!({"cpu":env.cpu,"total":env.total_physical_bytes,"available":s.available_physical_bytes,"process":s.aether.as_ref().map(|a|a.working_set_bytes),"ollama_candidates":model,"attribution":s.backend_attribution});
                    Ok(())
                },
                |_| (),
            );
        }
        if ticks.is_multiple_of(300) {
            let mut o = cfg.clone();
            o.inference.backend = "ollama".into();
            let models = RuntimeBackend::new(&o).and_then(|b| b.list_models());
            let available = models.as_ref().is_ok_and(|v| {
                v.iter()
                    .any(|m| m.name == o.inference.model && !m.remote_reported)
            });
            *h.models.lock().unwrap() = json!({"ollama":models.is_ok(),"installed":available,"native_file":std::path::Path::new(&cfg.native.model_path).is_file()});
        }
        for job in h.jobs.lock().unwrap().iter() {
            let mut j = job.lock().unwrap();
            if j.result.is_none() && Instant::now() >= j.deadline {
                j.cancel.cancel();
                if j.seq == 1 {
                    j.finish(Reply::new("timed_out", Value::Null))
                }
            }
        }
        ticks += 1;
        std::thread::sleep(Duration::from_millis(100))
    }
}
type Answer = std::result::Result<Response, (u16, &'static str)>;
fn ok(v: Value) -> Answer {
    Ok(Json(v).into_response())
}
async fn handle(State(h): State<Arc<Hub>>, req: Http) -> Response {
    let now = Instant::now();
    let id = Uuid::new_v4().to_string();
    let mut r = match dispatch(&h, req).await {
        Ok(r) => r,
        Err((code, error)) => (
            StatusCode::from_u16(code).unwrap(),
            Json(json!({"error":error,"id":id})),
        )
            .into_response(),
    };
    let headers = r.headers_mut();
    for (k, v) in [
        ("cache-control", "no-store"),
        ("x-frame-options", "DENY"),
        (
            "content-security-policy",
            "default-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'",
        ),
        ("referrer-policy", "no-referrer"),
        ("cross-origin-resource-policy", "same-origin"),
        ("x-content-type-options", "nosniff"),
    ] {
        headers.insert(k, v.parse().unwrap());
    }
    headers.insert("x-request-id", id.parse().unwrap());
    headers.insert(
        "x-handler-ns",
        now.elapsed().as_nanos().to_string().parse().unwrap(),
    );
    r
}
async fn dispatch(h: &Arc<Hub>, req: Http) -> Answer {
    let headers = req.headers();
    let head = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    if ["host", "origin", "sec-fetch-site", "authorization"]
        .iter()
        .any(|k| headers.get_all(*k).iter().count() > 1)
        || head("host") != Some(&h.host)
        || head("origin").is_some_and(|v| v != format!("http://{}", h.host))
        || head("sec-fetch-site").is_some_and(|s| !matches!(s, "none" | "same-origin"))
    {
        return Err((403, "local origin required"));
    }
    if req.uri().query().is_some() || req.uri().path().len() > 200 {
        return Err((400, "invalid URL"));
    }
    if head("content-length").is_some_and(|v| v.parse::<u64>().map_or(true, |n| n > 65536)) {
        return Err((413, "body limit"));
    }
    let path = req.uri().path().to_owned();
    let method = req.method().as_str().to_owned();
    if method == "GET" {
        let asset = match path.as_str() {
            "/" => Some(("text/html; charset=utf-8", include_str!("web/index.html"))),
            "/ui.js" => Some(("text/javascript; charset=utf-8", include_str!("web/ui.js"))),
            "/ui.css" => Some(("text/css", include_str!("web/ui.css"))),
            "/openapi.json" => Some(("application/json", include_str!("web/openapi.json"))),
            _ => None,
        };
        if let Some((mime, body)) = asset {
            return Ok(([("content-type", mime)], body).into_response());
        }
    }
    let p = path.strip_prefix("/api/v1/").ok_or((404, "unknown path"))?;
    if method == "POST" && p == "session" && head("x-aether") == Some("local") {
        return ok(json!({"token":h.key}));
    }
    if head("authorization") != Some(&format!("Bearer {}", h.key)) {
        return Err((401, "session required"));
    }
    let cfg = &h.app.c;
    if h.stop.requested() {
        return Err((503, "shutting down"));
    }
    let parts = p.split('/').collect::<Vec<_>>();
    if let ["requests", id, rest @ ..] = parts.as_slice() {
        let jobs = h.jobs.lock().unwrap();
        for job in jobs.iter() {
            let mut j = job.lock().unwrap();
            if j.id != *id {
                continue;
            }
            return match (method.as_str(), rest) {
                ("GET", []) => ok(
                    json!({"id":id,"result":j.result,"events":j.events,"external_unconfirmed":h.app.blocked.load(Ordering::Acquire)}),
                ),
                ("GET", ["events"]) => ok(json!({"events":j.events,"terminal":j.result.is_some()})),
                ("POST", ["cancel"]) => {
                    if j.result.is_none() {
                        j.cancel.cancel();
                        if j.seq == 1 {
                            j.finish(Reply::new("cancelled", Value::Null))
                        }
                    }
                    ok(json!({"id":id,"local_only":cfg.inference.backend=="ollama"}))
                }
                _ => Err((405, "invalid operation")),
            };
        }
        return Err((404, "unknown or expired request"));
    }
    if method == "GET" {
        match p {
            "health" => return ok(json!({"version":env!("CARGO_PKG_VERSION"),"ready":true})),
            "capabilities" => {
                return ok(
                    json!({"native":aether_inference::NATIVE,"semantic":aether_retrieval::SEMANTIC,"weights":h.app.local.weights.as_ref().is_some_and(|p|p.is_dir()),"learned":h.app.policy.as_ref().is_some_and(|p|p.is_file()),"blocked":h.app.blocked.load(Ordering::Acquire)}),
                );
            }
            "models" => return ok(h.models.lock().unwrap().clone()),
            "system" => {
                let recent=h.jobs.lock().unwrap().iter().rev().map(|j|{let j=j.lock().unwrap();json!({"id":j.id,"state":j.result.as_ref().map(|r|&r.status),"events":j.seq})}).collect::<Vec<_>>();
                return ok(json!({"memory":*h.system.lock().unwrap(),"recent":recent}));
            }
            "config" => {
                return ok(
                    json!({"backend":cfg.inference.backend,"model":cfg.inference.model,"max_tokens":cfg.inference.max_output_tokens,"timeout":cfg.runtime.request_timeout_seconds,"budget_mib":cfg.runtime.memory_budget_mib,"minimum_mib":cfg.execution.minimum_available_memory_mib,"memory_policy":cfg.execution.memory_policy}),
                );
            }
            "indexes" => return ok(json!(h.app.indexes())),
            "benchmarks" => return ok(json!(h.app.runs())),
            _ => (),
        }
    }
    let invalid = (422, "invalid request fields");
    let op = if let ("GET", ["benchmarks", id]) | ("POST", ["benchmarks", id, "audit"]) =
        (method.as_str(), parts.as_slice())
    {
        if !valid(id) {
            return Err(invalid);
        }
        Operation::Inspect(id.to_string())
    } else {
        if method != "POST" {
            return Err((405, "POST required"));
        }
        if head("content-type").and_then(|v| v.split(';').next()) != Some("application/json") {
            return Err((415, "JSON required"));
        }
        let b = tokio::time::timeout(Duration::from_secs(5), to_bytes(req.into_body(), 65536))
            .await
            .map_err(|_| (408, "body timeout"))?
            .map_err(|_| (413, "body limit"))?;
        match p {
            "benchmarks/compare" => {
                let pair: Pair = serde_json::from_slice(&b).map_err(|_| invalid)?;
                if !valid(&pair.baseline)
                    || !valid(&pair.candidate)
                    || pair.baseline == pair.candidate
                {
                    return Err(invalid);
                }
                Operation::Compare(pair)
            }
            "verify" => Operation::Verify(serde_json::from_slice(&b).map_err(|_| invalid)?),
            "route" | "plan" | "run" | "infer" | "ask" | "search" => {
                let t: Task = serde_json::from_slice(&b).map_err(|_| invalid)?;
                let retrieval = matches!(p, "search" | "ask");
                if t.prompt.trim().is_empty()
                    || t.prompt.len() > 8192
                    || t.max_tokens
                        .is_some_and(|n| n == 0 || n > cfg.inference.max_output_tokens)
                    || t.index.as_deref().is_some_and(|i| !valid(i))
                    || (!retrieval && (t.mode.is_some() || t.policy.is_some() || t.index.is_some()))
                    || t.recovery && (!t.verified || p != "ask")
                    || t.verified && !matches!(p, "ask" | "run")
                    || t.deterministic_only && !matches!(p, "route" | "plan" | "run")
                {
                    return Err(invalid);
                }
                if retrieval {
                    if !h
                        .app
                        .indexes()
                        .contains(t.index.as_ref().unwrap_or(&"example".to_string()))
                    {
                        return Err((404, "index unavailable"));
                    }
                    let mode = t.mode.as_deref().unwrap_or("lexical");
                    if !matches!(mode, "lexical" | "dense" | "hybrid")
                        || mode != "lexical"
                            && (!aether_retrieval::SEMANTIC
                                || h.app.local.weights.is_none()
                                || t.index.as_deref().unwrap_or("example") == "example")
                    {
                        return Err((422, "retrieval mode unavailable"));
                    }
                    if let Some(policy) = &t.policy {
                        if policy == "learned" {
                            if mode != "lexical" || h.app.policy.is_none() {
                                return Err(invalid);
                            }
                        } else {
                            serde_json::from_value::<aether_retrieval::context::Policy>(json!(
                                policy
                            ))
                            .map_err(|_| invalid)?;
                        }
                    }
                }
                Operation::Task(p.into(), t)
            }
            _ => return Err((404, "unknown operation")),
        }
    };
    let id = Uuid::new_v4().to_string();
    let start = Instant::now();
    let deadline = aether_execution::deadline(cfg, start);
    let mut record = Record {
        id: id.clone(),
        start,
        deadline,
        cancel: Cancellation::default(),
        events: VecDeque::new(),
        seq: 0,
        result: None,
    };
    record.event("accepted", Value::Null);
    let job = Arc::new(Mutex::new(record));
    let mut jobs = h.jobs.lock().unwrap();
    h.tx.try_send((job.clone(), op))
        .map_err(|_| (429, "runtime busy"))?;
    if jobs.len() >= 24
        && let Some(i) = jobs.iter().position(|j| j.lock().unwrap().result.is_some())
    {
        jobs.remove(i);
    }
    jobs.push_back(job);
    Ok((StatusCode::ACCEPTED, Json(json!({"id":id}))).into_response())
}

pub fn serve(
    c: Config,
    local: retrieve::Local,
    port: u16,
    no_browser: bool,
    policy: Option<PathBuf>,
    stop: Cancellation,
) -> Result<()> {
    let app = App::new(c, local, policy)?;
    let listener = std::net::TcpListener::bind(("127.0.0.1", port))
        .context("cannot bind local dashboard. Try --port 0 or another free port")?;
    listener.set_nonblocking(true)?;
    let host = listener.local_addr()?.to_string();
    let (tx, rx) = mpsc::sync_channel(2);
    let h = Arc::new(Hub {
        host: host.clone(),
        key: Uuid::new_v4().to_string(),
        app,
        jobs: Mutex::new(VecDeque::new()),
        tx,
        models: Mutex::new(json!({})),
        system: Mutex::new(json!({})),
        stop: stop.clone(),
    });
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let w = h.clone();
    let m = h.clone();
    let work = std::thread::spawn(move || worker(w, rx));
    let samples = std::thread::spawn(move || monitor(m));
    println!("AETHER http://{host}/  (Ctrl+C to stop)");
    if !no_browser {
        #[cfg(windows)]
        let _ = std::process::Command::new("explorer.exe")
            .arg(format!("http://{host}/"))
            .spawn();
        #[cfg(not(windows))]
        let _ = std::process::Command::new(if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        })
        .arg(format!("http://{host}/"))
        .spawn();
    }
    let result=runtime.block_on(async{
 let socket=connections::Connections(tokio::net::TcpListener::from_std(listener)?,Arc::new(tokio::sync::Semaphore::new(32)));
 let app=Router::new().fallback(handle).with_state(h.clone());
 tokio::select!{r=axum::serve(socket,app)=>r,_=async{while !stop.requested(){tokio::time::sleep(Duration::from_millis(50)).await}}=>Ok(())}
 });
    stop.cancel();
    for job in h.jobs.lock().unwrap().iter() {
        job.lock().unwrap().cancel.cancel()
    }
    let a = work.join();
    let b = samples.join();
    for job in h.jobs.lock().unwrap().iter() {
        job.lock()
            .unwrap()
            .finish(Reply::new("cancelled", Value::Null))
    }
    ensure!(a.is_ok() && b.is_ok(), "worker stopped unexpectedly");
    Ok(result?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retained_events_and_deadline() {
        let start = Instant::now();
        let mut j = Record {
            id: String::new(),
            start,
            deadline: start,
            cancel: Cancellation::default(),
            events: VecDeque::new(),
            seq: 0,
            result: None,
        };
        for _ in 0..200 {
            j.event("fragment", Value::Null)
        }
        j.finish(Reply::done(Value::Null));
        j.finish(Reply::done(Value::Null));
        assert_eq!(j.result.unwrap().status, "timed_out");
        assert_eq!(j.events.len(), 96);
        assert_eq!(j.seq, 201)
    }
    #[test]
    fn contract_and_identifiers() {
        let spec: Value = serde_json::from_str(include_str!("web/openapi.json")).unwrap();
        assert_eq!(spec["paths"].as_object().unwrap().len(), 21);
        for n in ["..", "a/b", "C:\\temp", "a.sqlite", "%2e%2e", ""] {
            assert!(!valid(n))
        }
        assert!(valid("example"));
    }
}
