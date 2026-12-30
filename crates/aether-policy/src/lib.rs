#![forbid(unsafe_code)]
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
    time::Instant,
};
mod linear;
pub use linear::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    Top1,
    Top3,
    Top5,
    Cost,
    Mmr,
    Knapsack,
    Adaptive,
}
pub const ACTIONS: [Action; 7] = [
    Action::Top1,
    Action::Top3,
    Action::Top5,
    Action::Cost,
    Action::Mmr,
    Action::Knapsack,
    Action::Adaptive,
];
pub const N: usize = 20;
pub const SCHEMA: [&str; N] = [
    "query_bytes",
    "terms",
    "numeric",
    "identifiers",
    "unique_fraction",
    "compound",
    "compare",
    "structured",
    "hits",
    "sources",
    "top_score",
    "relative_gap",
    "score_mean",
    "score_sd",
    "allowance_bytes",
    "top_cost_fraction",
    "total_cost_fraction",
    "min_bytes",
    "duplicate_fraction",
    "top_overlap",
];
pub type Features = [f64; N];
pub type Mask = [bool; 7];
pub fn fingerprint(v: &impl Serialize) -> String {
    format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(v).expect("schema serialization"))
    )
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub enum Target {
    Facts,
    Conflict,
    Unsupported,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Reward(pub [f64; 4]);
impl Default for Reward {
    fn default() -> Self {
        Self([0.55, 0.25, 0.1, 0.1])
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Outcome {
    pub target: Target,
    pub complete: Option<bool>,
    pub recall: Option<f64>,
    pub precision: Option<f64>,
    pub cost: f64,
    pub abstain: bool,
}
impl Outcome {
    pub fn new(
        target: Target,
        counts: (usize, usize, usize),
        bytes: usize,
        budget: usize,
        abstain: bool,
    ) -> Result<Self> {
        let (found, required, selected) = counts;
        ensure!(
            budget > 0
                && bytes <= budget
                && found <= required
                && found <= selected
                && (target == Target::Unsupported) == (required == 0)
                && (target != Target::Conflict || required >= 2),
            "invalid outcome"
        );
        Ok(Self {
            target,
            complete: (required > 0).then_some(found == required),
            recall: (required > 0).then(|| found as f64 / required as f64),
            precision: (required > 0 && selected > 0).then(|| found as f64 / selected as f64),
            cost: bytes as f64 / budget as f64,
            abstain,
        })
    }
    pub fn reward(&self, w: Reward) -> f64 {
        if self.target == Target::Unsupported {
            return f64::from(self.abstain);
        }
        if self.recall.unwrap_or_default() == 0.
            || (self.target == Target::Conflict && self.complete != Some(true))
        {
            return 0.;
        }
        let [c, r, p, b] = w.0;
        (c * f64::from(self.complete == Some(true))
            + r * self.recall.unwrap_or_default()
            + p * self.precision.unwrap_or_default()
            + b * (1. - self.cost))
            .clamp(0., 1.)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Artifact {
    pub version: String,
    pub schema: Vec<String>,
    pub schema_hash: String,
    pub actions: [Action; 7],
    pub action_hash: String,
    pub selector: String,
    pub retrieval: String,
    pub reward: Reward,
    pub train: String,
    pub validation: String,
    pub revision: String,
    pub seed: u64,
    pub ridge: Ridge,
    pub margin: f64,
}
const VERSION: &str = "lexical-ridge-v1";
pub const MAX: u64 = 1024 * 1024;
impl Artifact {
    pub fn new(
        ridge: Ridge,
        selector: String,
        train: String,
        validation: String,
        revision: String,
        margin: f64,
    ) -> Self {
        Self {
            version: VERSION.into(),
            schema: SCHEMA.map(String::from).to_vec(),
            schema_hash: fingerprint(&SCHEMA),
            actions: ACTIONS,
            action_hash: fingerprint(&ACTIONS),
            selector,
            retrieval: "lexical/no-embedding".into(),
            reward: Reward::default(),
            train,
            validation,
            revision,
            seed: 42,
            ridge,
            margin,
        }
    }
    pub fn validate(&self, selector: &str) -> Result<()> {
        ensure!(
            self.version == VERSION
                && self.actions == ACTIONS
                && self.action_hash == fingerprint(&ACTIONS)
                && self.schema == SCHEMA
                && self.schema_hash == fingerprint(&SCHEMA)
                && self.selector == selector
                && self.retrieval == "lexical/no-embedding"
                && self.reward == Reward::default()
                && (0.0..=1.0).contains(&self.margin),
            "incompatible policy"
        );
        ensure!(
            [&self.train, &self.validation, &self.selector]
                .iter()
                .all(|v| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit()))
                && self.train != self.validation
                && !self.revision.is_empty(),
            "invalid training provenance"
        );
        self.ridge.validate()
    }
    pub fn load(p: &Path, selector: &str) -> Result<Self> {
        let mut buf = Vec::new();
        let file = File::open(p)?;
        ensure!(file.metadata()?.is_file(), "regular policy file required");
        file.take(MAX + 1).read_to_end(&mut buf)?;
        ensure!(buf.len() <= MAX as usize, "oversized policy");
        let model: Self = serde_json::from_slice(&buf)?;
        model.validate(selector)?;
        Ok(model)
    }
    pub fn save(&self, p: &Path) -> Result<()> {
        self.validate(&self.selector)?;
        let bytes = serde_json::to_vec(self)?;
        ensure!(bytes.len() <= MAX as usize, "oversized policy");
        File::create_new(p)?.write_all(&bytes)?;
        Ok(())
    }
}
#[cfg(test)]
mod tests;
