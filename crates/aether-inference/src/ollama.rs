use super::*;
use aether_core::Config;
use anyhow::{Context, bail, ensure};
use reqwest::{
    blocking::{Client, RequestBuilder},
    redirect, retry,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

pub struct Ollama {
    client: Client,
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

fn send(builder: RequestBuilder) -> Result<Value> {
    let response = builder.send().map_err(classify)?;
    let status = response.status();
    let bytes = response.bytes().map_err(classify)?;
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
        let client = Client::builder()
            .no_proxy()
            .redirect(redirect::Policy::none())
            .retry(retry::never())
            .timeout(Duration::from_secs(config.runtime.request_timeout_seconds))
            .build()?;
        Ok(Self {
            client,
            config: config.clone(),
            selected: None,
        })
    }
    fn url(&self, path: &str) -> String {
        format!("{}/api/{path}", self.config.inference.base_url)
    }
    fn get(&self, path: &str) -> Result<Value> {
        send(self.client.get(self.url(path)))
    }
    fn observe(&self) -> Result<Residency> {
        let list: List = serde_json::from_value(self.get("ps")?)?;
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
        let info = send(
            self.client
                .post(self.url("show"))
                .json(&json!({"model":name})),
        )?;
        local(&info)?;
        ensure!(info["details"].is_object(), "invalid Ollama model details");
        self.selected = Some((version.clone(), model.digest.clone()));
        Ok(Metadata { version, model })
    }
    fn residency(&self) -> Residency {
        self.observe().unwrap_or_else(|e| Residency {
            state: "unknown",
            size_vram_bytes: None,
            observation_error: Some(format!("{e:#}")),
            digest_conflict: None,
        })
    }
    fn generate(&mut self, req: &Request<'_>) -> Result<Response> {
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
        let builder = self.client.post(self.url("chat")).json(&payload(req));
        let start = Instant::now();
        let body = send(builder)?;
        let client_wall_ns = start.elapsed().as_nanos().try_into()?;
        local(&body)?;
        let chat: Chat = serde_json::from_value(body).context("invalid chat response")?;
        ensure!(
            chat.model == req.settings.model,
            "unexpected response model {}",
            chat.model
        );
        Ok(Response {
            request_id: req.id.clone(),
            model: chat.model,
            text: chat.message.content,
            done: chat.done,
            done_reason: chat.done_reason,
            backend_version: version.clone(),
            client_wall_ns,
            timings: Timings {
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
