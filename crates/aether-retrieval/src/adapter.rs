use crate::{EmbeddingProvider, Metadata, validate_vector};
use anyhow::{Context, Result, bail, ensure};
use std::path::Path;
use tokenizers::Tokenizer;
use vectra::{EmbeddingRole, EmbeddingRuntime, ModelKind, RuntimeConfig};
const REV: &str = "2b3eebde83d3f0c92749c63a2170ddc98d05f6bf";
struct Adapter {
    runtime: EmbeddingRuntime,
    raw: Tokenizer,
    meta: Metadata,
}
pub fn load(dir: &Path, model: &str) -> Result<Box<dyn EmbeddingProvider>> {
    let kind = match model {
        "minilm" => ModelKind::MiniLm,
        "e5" => ModelKind::MultilingualE5Small,
        _ => bail!("expected minilm or e5"),
    };
    ensure!(
        dir.is_dir() && vectra::model_directory_exists(dir),
        "missing local embedding files; supply --model-dir"
    );
    let mut cfg = RuntimeConfig::for_model(kind);
    cfg.offline = true;
    cfg.model_dir = Some(dir.into());
    let runtime = EmbeddingRuntime::load_model(cfg, kind)
        .context("offline embedding initialization failed")?;
    let m = runtime.metadata();
    ensure!(
        m.device == "cpu"
            && m.dimension == 384
            && m.precision_policy == "f32"
            && m.artifact_equivalent_revision.as_deref() == Some(kind.revision()),
        "expected pinned CPU FP32 model artifacts"
    );
    let mut raw =
        Tokenizer::from_file(dir.join("tokenizer.json")).map_err(|e| anyhow::anyhow!("{e}"))?;
    raw.with_truncation(None)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    raw.with_padding(None);
    let meta = Metadata {
        provider: "vectra".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        revision: REV.into(),
        model: kind.id().into(),
        model_revision: kind.revision().into(),
        artifacts: m.artifacts.overall_sha256.clone(),
        tokenizer: m.artifacts.tokenizer_sha256.clone(),
        dimension: m.dimension,
        max_tokens: m.max_tokens,
        roles: if model == "e5" {
            "runtime query: / passage: "
        } else {
            "query/passage unprefixed"
        }
        .into(),
        backend: m.backend.into(),
        representation: "raw UTF8; masked mean; L2; f32le".into(),
    };
    Ok(Box::new(Adapter { runtime, raw, meta }))
}
impl EmbeddingProvider for Adapter {
    fn metadata(&self) -> &Metadata {
        &self.meta
    }
    fn tokens(&self, text: &str, query: bool) -> Result<usize> {
        ensure!(!text.trim().is_empty(), "empty embedding input");
        // Raw count has no truncation. Role-aware length includes special tokens
        // and any runtime prefix. Reject saturation even if the length fits exactly.
        let n = self
            .raw
            .encode(text, true)
            .map_err(|e| anyhow::anyhow!("{e}"))?
            .len();
        if n >= self.meta.max_tokens {
            return Ok(n);
        }
        let role = if query {
            EmbeddingRole::Query
        } else {
            EmbeddingRole::Passage
        };
        Ok(self.runtime.token_lengths_with_role(&[text.into()], role)?[0])
    }
    fn query(&self, text: &str) -> Result<Vec<f32>> {
        ensure!(
            self.tokens(text, true)? < self.meta.max_tokens,
            "query may truncate"
        );
        let v = self
            .runtime
            .embed_with_role(text, EmbeddingRole::Query)?
            .values;
        validate_vector(&v, self.meta.dimension)?;
        Ok(v)
    }
    fn passages(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        ensure!(!texts.is_empty(), "empty passage batch");
        for t in texts {
            ensure!(
                self.tokens(t, false)? < self.meta.max_tokens,
                "passage may truncate"
            )
        }
        let batch = self
            .runtime
            .embed_batch_with_role(texts, EmbeddingRole::Passage)?;
        batch
            .into_iter()
            .map(|e| {
                validate_vector(&e.values, self.meta.dimension)?;
                Ok(e.values)
            })
            .collect()
    }
}
