use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::path::Path;
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Metadata {
    pub provider: String,
    pub version: String,
    pub revision: String,
    pub model: String,
    pub model_revision: String,
    pub artifacts: String,
    pub tokenizer: String,
    pub dimension: usize,
    pub max_tokens: usize,
    pub roles: String,
    pub backend: String,
    pub representation: String,
}
impl Metadata {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            (1..=4096).contains(&self.dimension) && (4..=8192).contains(&self.max_tokens),
            "invalid embedding dimensions"
        );
        for s in [
            &self.provider,
            &self.version,
            &self.revision,
            &self.model,
            &self.model_revision,
            &self.artifacts,
            &self.tokenizer,
            &self.roles,
            &self.backend,
            &self.representation,
        ] {
            ensure!(!s.trim().is_empty(), "missing embedding metadata")
        }
        Ok(())
    }
}
pub fn validate_vector(v: &[f32], dim: usize) -> Result<()> {
    ensure!(dim > 0 && v.len() == dim, "wrong embedding dimension");
    let norm: f64 = v.iter().map(|&x| f64::from(x).powi(2)).sum();
    ensure!((norm - 1.).abs() < 1e-3, "expected a finite unit embedding");
    Ok(())
}
pub trait EmbeddingProvider {
    fn metadata(&self) -> &Metadata;
    fn tokens(&self, text: &str, query: bool) -> Result<usize>;
    fn query(&self, text: &str) -> Result<Vec<f32>>;
    fn passages(&self, texts: &[String]) -> Result<Vec<Vec<f32>>>;
}
pub const SEMANTIC: bool = cfg!(feature = "semantic-search");
pub fn load(dir: &Path, model: &str) -> Result<Box<dyn EmbeddingProvider>> {
    #[cfg(feature = "semantic-search")]
    {
        crate::adapter::load(dir, model)
    }
    #[cfg(not(feature = "semantic-search"))]
    {
        let _ = (dir, model);
        anyhow::bail!("semantic-search feature disabled; rebuild with --features semantic-search")
    }
}
