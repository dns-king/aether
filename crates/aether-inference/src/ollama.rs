use super::*;
use aether_core::Config;
use anyhow::{Context, bail, ensure};
use reqwest::{Client, RequestBuilder, redirect, retry};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

pub struct Ollama {
    discovery: Option<(Instant, Cancellation)>,
    client: Client,
    runtime: tokio::runtime::Runtime,
    config: Config,
    selected: Option<(String, Option<String>)>,
}
#[derive(Deserialize)]
struct List {
    models: Vec<Entry>,
}
#[derive(Deserialize)]
struct Entry {
    name: String,
    digest: Option<String>,
    size: Option<u64>,
    details: Option<Details>,
    size_vram: Option<u64>,
    remote_model: Option<String>,
    remote_host: Option<String>,
}
#[derive(Deserialize, Default)]
struct Details {
    family: Option<String>,
    parameter_size: Option<String>,
    quantization_level: Option<String>,
}
#[derive(Deserialize)]
struct Chat {
    model: String,
    message: Message,
    done: bool,
    done_reason: Option<String>,
    total_duration: Option<u64>,
    load_duration: Option<u64>,
    prompt_eval_count: Option<u64>,
    prompt_eval_duration: Option<u64>,
    eval_count: Option<u64>,
    eval_duration: Option<u64>,
}
#[derive(Deserialize)]
struct Message {
    content: String,
}

async fn send(builder: RequestBuilder) -> Result<Value> {
    let response = builder.send().await.map_err(classify)?;
    let status = response.status();
    let bytes = response.bytes().await.map_err(classify)?;
    let value = serde_json::from_slice::<Value>(&bytes);
    if let Ok(body) = &value
        && let Some(err) = body.get("error")
    {
        bail!("Ollama {status}: {err}")
    }
    ensure!(status.is_success(), "Ollama HTTP {status}");
    value.context("invalid Ollama JSON")
}
fn classify(err: reqwest::Error) -> anyhow::Error {
    let kind = if err.is_timeout() {
        "request timeout"
    } else if err.is_connect() {
        "connection failed, is Ollama running?"
    } else {
        "HTTP transport failure"
    };
    anyhow::Error::new(err).context(kind)
}
fn local(body: &Value) -> Result<()> {
    for key in ["remote_model", "remote_host"] {
        ensure!(
            body.get(key).is_none_or(|x| x.is_null() || x == ""),
            "remote Ollama model refused"
        );
    }
    Ok(())
}
impl Ollama {
    pub fn new(config: &Config) -> Result<Self> {
        config.validate()?;
        ensure!(
            config.inference.backend == "ollama",
            "Ollama requires validated Ollama configuration"
        );
        let client = Client::builder()
            .no_proxy()
            .redirect(redirect::Policy::none())
            .retry(retry::never())
            .timeout(Duration::from_secs(config.runtime.request_timeout_seconds))
            .build()?;
        Ok(Self {
            client,
            discovery: None,
            runtime: tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?,
            config: config.clone(),
            selected: None,
        })
    }
    fn url(&self, path: &str) -> String {
        format!("{}/api/{path}", self.config.inference.base_url)
    }
    fn bounded(
        &self,
        builder: RequestBuilder,
        guard: Option<(Instant, &Cancellation)>,
    ) -> Result<Value> {
        self.runtime.block_on(async {
            if let Some((deadline, cancel)) = guard {
                ensure!(Instant::now() < deadline, "request timeout");
                tokio::select! {biased;
                    _=cancel.cancelled()=>bail!("cancelled"),
                    _=tokio::time::sleep_until(deadline.into())=>bail!("request timeout"),
                    body=send(builder)=>body
                }
            } else {
                send(builder).await
            }
        })
    }
    pub fn discover_until(&mut self, deadline: Instant, cancel: Cancellation) -> Result<Metadata> {
        self.discovery = Some((deadline, cancel));
        let result = self.backend_metadata();
        self.discovery = None;
        result
    }
    fn discovery_guard(&self) -> Option<(Instant, &Cancellation)> {
        self.discovery.as_ref().map(|(d, c)| (*d, c))
    }
    fn get(&self, path: &str) -> Result<Value> {
        self.bounded(
            self.client.get(self.url(path)).timeout(Duration::from_secs(
                self.config.runtime.request_timeout_seconds.min(5),
            )),
            self.discovery_guard(),
        )
    }
    fn observe(&self, guard: Option<(Instant, &Cancellation)>) -> Result<Residency> {
        let list: List = serde_json::from_value(self.bounded(
            self.client.get(self.url("ps")).timeout(Duration::from_secs(
                self.config.runtime.request_timeout_seconds.min(5),
            )),
            guard,
        )?)?;
        let digest = self.selected.as_ref().and_then(|x| x.1.as_ref());
        // Check every exact tag before accepting a resident alias of the expected digest.
        let mut matched = None;
        for m in list.models {
            let same_name = m.name == self.config.inference.model;
            let observed = m.digest.as_ref().filter(|s| !s.is_empty());
            if same_name
                && let (Some(a), Some(b)) = (digest, observed)
                && a != b
            {
                let conflict = DigestConflict {
                    expected: a.clone(),
                    observed: b.clone(),
                };
                return Ok(Residency {
                    state: "conflict",
                    size_vram_bytes: m.size_vram,
                    observation_error: Some(conflict.to_string()),
                    digest_conflict: Some(conflict),
                });
            }
            if same_name || (matched.is_none() && digest.is_some() && observed == digest) {
                matched = Some(m);
            }
        }
        Ok(Residency {
            state: if matched.is_some() {
                "resident"
            } else {
                "unloaded"
            },
            size_vram_bytes: matched.and_then(|m| m.size_vram),
            observation_error: None,
            digest_conflict: None,
        })
    }
}
fn payload(req: &Request<'_>) -> Value {
    let i = &req.settings;
    let mut messages = Vec::with_capacity(2);
    if let Some(s) = req.system {
        messages.push(json!({"role":"system","content":s}));
    }
    messages.push(json!({"role":"user","content":req.prompt}));
    let mut body = json!({
        "model": i.model,
        "stream": false,
        "messages": messages,
        "options": {
            "num_ctx": i.context_length,
            "num_predict": i.max_output_tokens,
            "temperature": i.temperature,
            "seed": i.seed,
            "num_gpu": 0
        }
    });
    if let Some(t) = i.num_thread {
        body["options"]["num_thread"] = json!(t);
    }
    if let Some(s) = i.keep_alive_seconds {
        body["keep_alive"] = json!(format!("{s}s"));
    }
    body
}
impl Backend for Ollama {
    fn health_check(&self) -> Result<String> {
        Ok(self.get("version")?["version"]
            .as_str()
            .filter(|v| !v.is_empty())
            .context("missing version")?
            .into())
    }
    fn list_models(&self) -> Result<Vec<Model>> {
        let list: List = serde_json::from_value(self.get("tags")?)?;
        Ok(list
            .models
            .into_iter()
            .map(|item| {
                let d = item.details.unwrap_or_default();
                Model {
                    remote_reported: item.remote_model.is_some_and(|s| !s.is_empty())
                        || item.remote_host.is_some_and(|s| !s.is_empty()),
                    name: item.name,
                    digest: item.digest.filter(|s| !s.is_empty()),
                    stored_bytes: item.size,
                    family: d.family,
                    parameter_size: d.parameter_size,
                    quantization_level: d.quantization_level,
                }
            })
            .collect())
    }
    fn backend_metadata(&mut self) -> Result<Metadata> {
        self.selected = None;
        let version = self.health_check()?;
        let name = &self.config.inference.model;
        let model = self
            .list_models()?
            .into_iter()
            .find(|m| m.name == *name)
            .with_context(|| {
                format!("model '{name}' is not installed. Check 'aether models list'")
            })?;
        ensure!(
            !model.remote_reported
                && !name.to_ascii_lowercase().ends_with(":cloud")
                && !name.to_ascii_lowercase().ends_with("-cloud"),
            "cloud model refused"
        );
        let info = self.bounded(
            self.client
                .post(self.url("show"))
                .json(&json!({"model":name})),
            self.discovery_guard(),
        )?;
        local(&info)?;
        ensure!(info["details"].is_object(), "invalid Ollama model details");
        self.selected = Some((version.clone(), model.digest.clone()));
        Ok(Metadata { version, model })
    }
    fn residency(&self) -> Residency {
        self.residency_until(
            Instant::now() + Duration::from_secs(5),
            &Cancellation::default(),
        )
    }
    fn residency_until(&self, deadline: Instant, cancel: &Cancellation) -> Residency {
        self.observe(Some((deadline, cancel)))
            .unwrap_or_else(|e| Residency {
                state: "unknown",
                size_vram_bytes: None,
                observation_error: Some(format!("{e:#}")),
                digest_conflict: None,
            })
    }
    fn generate(&mut self, req: &Request<'_>) -> Result<Response> {
        let mut sink = |_: Event<'_>| Ok(());
        let mut io = Delivery::new(
            &req.id,
            false,
            Cancellation::default(),
            Instant::now() + Duration::from_secs(self.config.runtime.request_timeout_seconds),
            &mut sink,
        );
        self.controlled(req, &mut io)
    }
    fn controlled(&mut self, req: &Request<'_>, io: &mut Delivery<'_>) -> Result<Response> {
        let (version, _) = self
            .selected
            .as_ref()
            .context("discover selected model first")?;
        let mut cfg = self.config.clone();
        cfg.inference = req.settings.clone();
        cfg.validate()?;
        ensure!(
            req.settings.model == self.config.inference.model && !req.prompt.trim().is_empty(),
            "model mismatch or empty prompt"
        );
        let mut body = payload(req);
        body["stream"] = json!(io.stream);
        let builder = self.client.post(self.url("chat")).json(&body);
        let cancel = io.cancel.clone();
        let deadline = io.deadline;
        let (chat, client_wall_ns) = self.runtime.block_on(async {
            tokio::select! {biased;
                _=cancel.cancelled()=>bail!("cancelled"),
                _=tokio::time::sleep_until(deadline.into())=>bail!("request timeout"),
                v=receive(builder,&req.settings.model,io)=>v
            }
        })?;
        Ok(Response {
            request_id: req.id.clone(),
            model: chat.model,
            text: chat.message.content,
            done: chat.done,
            done_reason: chat.done_reason,
            backend_version: version.clone(),
            client_wall_ns,
            timings: Timings {
                native: None,
                total_duration_ns: chat.total_duration,
                load_duration_ns: chat.load_duration,
                prompt_eval_count: chat.prompt_eval_count,
                prompt_eval_duration_ns: chat.prompt_eval_duration,
                eval_count: chat.eval_count,
                eval_duration_ns: chat.eval_duration,
            },
        })
    }
}

async fn receive(
    builder: RequestBuilder,
    model: &str,
    io: &mut Delivery<'_>,
) -> Result<(Chat, u64)> {
    io.check()?;
    io.start = Instant::now();
    if !io.stream {
        let body = send(builder).await?;
        let wall = io.elapsed();
        local(&body)?;
        let chat: Chat = serde_json::from_value(body).context("invalid chat response")?;
        ensure!(
            chat.model == model,
            "unexpected response model {}",
            chat.model
        );
        return Ok((chat, wall));
    }
    let mut response = builder.send().await.map_err(classify)?;
    ensure!(
        response.status().is_success(),
        "Ollama HTTP {}",
        response.status()
    );
    let mut decoder = Decoder::default();
    while let Some(bytes) = response.chunk().await.map_err(classify)? {
        io.check()?;
        if !bytes.is_empty() {
            io.data()?;
        }
        if let Some(chat) = decoder.push(&bytes, model, io)? {
            return Ok((chat, io.elapsed()));
        }
    }
    let chat = decoder
        .push(b"\n", model, io)?
        .context("unexpected EOF before done=true")?;
    Ok((chat, io.elapsed()))
}

#[derive(Default)]
struct Decoder(Vec<u8>);
impl Decoder {
    fn push(&mut self, bytes: &[u8], model: &str, io: &mut Delivery<'_>) -> Result<Option<Chat>> {
        for part in bytes.split_inclusive(|b| *b == b'\n') {
            io.check()?;
            ensure!(
                self.0.len() + part.len() <= 1048576,
                "oversized streaming record"
            );
            self.0.extend_from_slice(part);
            if !part.ends_with(b"\n") {
                continue;
            }
            if self.0.iter().all(u8::is_ascii_whitespace) {
                self.0.clear();
                continue;
            }
            let mut value: Value =
                serde_json::from_slice(&self.0).context("invalid streaming JSON")?;
            self.0.clear();
            if let Some(e) = value.get("error") {
                bail!("Ollama stream error: {e}")
            }
            local(&value)?;
            ensure!(
                value["model"] == model,
                "unexpected response model {}",
                value["model"]
            );
            let done = value["done"].as_bool().context("missing done flag")?;
            if let Some(message) = value.get("message") {
                ensure!(
                    message.is_object() && message.get("role").is_none_or(|r| r == "assistant"),
                    "invalid assistant message"
                );
                if let Some(content) = message.get("content") {
                    ensure!(content.is_string(), "invalid assistant content");
                }
            }
            let mut chat = if done {
                if value.get("message").is_none() {
                    value["message"] = json!({});
                }
                if value["message"].get("content").is_none() {
                    value["message"]["content"] = json!("");
                }
                Some(serde_json::from_value::<Chat>(value.take())?)
            } else {
                None
            };
            let now = io.elapsed();
            io.latency.first_record_ns.get_or_insert(now);
            if let Some(c) = chat.as_mut() {
                io.content(&c.message.content)?;
                io.latency.terminal_ns = Some(io.latency.last_visible_ns.unwrap_or(now).max(now));
                c.message.content = std::mem::take(&mut io.text);
                return Ok(chat);
            }
            if let Some(text) = value["message"]["content"].as_str() {
                io.content(text)?;
            }
        }
        Ok(None)
    }
}

#[test]
fn decode_at_every_byte_boundary() {
    let bytes="\r\n{\"model\":\"m\",\"done\":false,\"message\":{\"thinking\":\"hidden\"}}\r\n{\"model\":\"m\",\"done\":false,\"message\":{\"content\":\"🦀\"}}\n{\"model\":\"m\",\"done\":true,\"eval_count\":7,\"eval_duration\":21}\n".as_bytes();
    for split in 0..bytes.len() {
        let mut sink = |_: Event<'_>| Ok(());
        let mut io = Delivery::new(
            "id",
            true,
            Cancellation::default(),
            Instant::now() + Duration::from_secs(2),
            &mut sink,
        );
        let mut decoder = Decoder::default();
        assert!(
            decoder
                .push(&bytes[..split], "m", &mut io)
                .unwrap()
                .is_none()
        );
        let c = decoder
            .push(&bytes[split..], "m", &mut io)
            .unwrap()
            .unwrap();
        assert_eq!(c.message.content, "🦀");
        assert_eq!(c.eval_count, Some(7));
        assert_eq!(c.eval_duration, Some(21));
        assert_eq!(io.latency.delivery_ns, Some(0));
        assert_eq!(io.latency.content_events, Some(1));
    }
}
#[test]
fn incomplete_buffer_limit() {
    let mut sink = |_: Event<'_>| Ok(());
    let mut io = Delivery::new(
        "id",
        true,
        Cancellation::default(),
        Instant::now() + Duration::from_secs(2),
        &mut sink,
    );
    assert!(
        Decoder::default()
            .push(&vec![b'a'; 1048577], "m", &mut io)
            .is_err()
    );
}
