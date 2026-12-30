#![forbid(unsafe_code)]
mod engine;
mod ollama;
use aether_core::Inference;
use anyhow::Result;
pub use engine::*;
pub use ollama::Ollama;
use serde::Serialize;
use uuid::Uuid;

#[derive(Debug, Serialize, Clone)]
pub struct Model {
    pub remote_reported: bool,
    pub name: String,
    pub digest: Option<String>,
    pub family: Option<String>,
    pub parameter_size: Option<String>,
    pub quantization_level: Option<String>,
    pub stored_bytes: Option<u64>,
}
#[derive(Debug, Serialize)]
pub struct Metadata {
    pub version: String,
    pub model: Model,
}

#[derive(Debug, Serialize, Clone)]
pub struct DigestConflict {
    pub expected: String,
    pub observed: String,
}

impl std::fmt::Display for DigestConflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "loaded digest mismatch (expected {}, observed {})",
            self.expected, self.observed
        )
    }
}
impl std::error::Error for DigestConflict {}

#[derive(Debug, Serialize)]
pub struct Residency {
    pub state: &'static str,
    pub size_vram_bytes: Option<u64>,
    pub observation_error: Option<String>,
    pub digest_conflict: Option<DigestConflict>,
}

pub struct Request<'a> {
    pub id: String,
    pub prompt: &'a str,
    pub system: Option<&'a str>,
    pub settings: Inference,
}
impl<'a> Request<'a> {
    pub fn new(settings: &Inference, prompt: &'a str, system: Option<&'a str>) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            settings: settings.clone(),
            prompt,
            system,
        }
    }
}
#[derive(Debug, Serialize, Default)]
pub struct Timings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native: Option<serde_json::Value>,
    pub total_duration_ns: Option<u64>,
    pub load_duration_ns: Option<u64>,
    pub prompt_eval_count: Option<u64>,
    pub prompt_eval_duration_ns: Option<u64>,
    pub eval_count: Option<u64>,
    pub eval_duration_ns: Option<u64>,
}
#[derive(Debug, Serialize)]
pub struct Response {
    pub request_id: String,
    pub model: String,
    pub text: String,
    pub done: bool,
    pub done_reason: Option<String>,
    pub timings: Timings,
    pub client_wall_ns: u64,
    pub backend_version: String,
}
pub trait Backend {
    fn invalidate(&mut self) {}
    fn health_check(&self) -> Result<String>;
    fn list_models(&self) -> Result<Vec<Model>>;
    fn backend_metadata(&mut self) -> Result<Metadata>;
    fn residency(&self) -> Residency;
    fn residency_until(&self, _deadline: std::time::Instant, _cancel: &Cancellation) -> Residency {
        self.residency()
    }
    fn controlled(
        &mut self,
        request: &Request<'_>,
        delivery: &mut Delivery<'_>,
    ) -> Result<Response> {
        anyhow::ensure!(!delivery.stream, "streaming unsupported");
        self.generate(request)
    }
    fn generate(&mut self, request: &Request<'_>) -> Result<Response>;
}

#[cfg(feature = "native-llama")]
mod native;
mod runtime;
pub use runtime::RuntimeBackend;

pub const NATIVE: bool = cfg!(feature = "native-llama");
