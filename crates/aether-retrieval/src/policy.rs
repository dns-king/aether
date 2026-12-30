//! Pre-selection features. Labels and post-selection evidence never cross this interface.
use crate::{
    Hit, Index, Limits, Mode,
    context::{self, Budget, Options, Policy},
    search::terms,
};
use aether_policy::{Action, Artifact, Decision, Features, Mask};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::{collections::BTreeSet, time::Instant};

pub fn identity() -> String {
    aether_policy::fingerprint(&(
        "lexical-v1",
        Options::default(),
        crate::hash(include_bytes!("context.rs")),
        crate::hash(include_bytes!("search.rs")),
        crate::hash(include_bytes!("policy.rs")),
    ))
}
pub fn apply(a: Action, l: &Limits) -> (Limits, Options) {
    let mut limits = l.clone();
    let policy = match a {
        Action::Top1 | Action::Top3 | Action::Top5 => {
            limits.top_k = l.top_k.min(match a {
                Action::Top1 => 1,
                Action::Top3 => 3,
                _ => 5,
            });
            Policy::TopK
        }
        Action::Cost => Policy::Cost,
        Action::Mmr => Policy::Mmr,
        Action::Knapsack => Policy::Knapsack,
        Action::Adaptive => Policy::Adaptive,
    };
    (
        limits,
        Options {
            policy,
            ..Default::default()
        },
    )
}
pub fn room(q: &str, b: Budget, l: &Limits) -> Result<usize> {
    l.validate()?;
    ensure!(
        !q.trim().is_empty() && q.len() <= 8192,
        "invalid policy question"
    );
    let base = context::render(q, &[], &[], Default::default()).len();
    Ok(b.allowance()?
        .checked_sub(base)
        .context("no context space")?
        .min(l.evidence_bytes))
}
pub fn mask(l: &Limits, room: usize, count: usize) -> Mask {
    if room == 0 || count == 0 {
        return [false; 7];
    }
    [
        true,
        l.top_k >= 3,
        l.top_k >= 5,
        true,
        true,
        count <= 64 && room <= 8192 && l.top_k <= 16,
        true,
    ]
}
pub fn features(idx: &Index, q: &str, hits: &[Hit], room: usize) -> Result<Features> {
    ensure!(
        q.len() <= 8192 && hits.len() <= 1000,
        "policy input too large"
    );
    let tokens = terms(q).collect::<Vec<_>>();
    let words: BTreeSet<_> = tokens.iter().cloned().collect();
    let has = |a: &[&str]| a.iter().any(|w| words.contains(*w));
    let n = tokens.len().max(1) as f64;
    let mut x = [0.; 20];
    x[0] = q.len() as f64;
    x[1] = tokens.len() as f64;
    x[2] = tokens
        .iter()
        .filter(|t| t.chars().all(char::is_numeric))
        .count() as f64;
    x[3] = tokens
        .iter()
        .filter(|t| {
            t.contains(['_', '-', '.'])
                || (t.chars().any(char::is_numeric) && t.chars().any(char::is_alphabetic))
        })
        .count() as f64;
    x[4] = words.len() as f64 / n;
    x[5] = has(&["and", "both", "plus", "also"]) as u8 as f64;
    x[6] = has(&["compare", "versus", "vs", "between", "difference"]) as u8 as f64;
    x[7] = has(&["json", "csv", "list", "table"]) as u8 as f64;
    x[8] = hits.len() as f64;
    x[14] = room as f64;
    if hits.is_empty() {
        return Ok(x);
    }
    let mut sources = BTreeSet::new();
    let mut digests = BTreeSet::new();
    let mut total = 0;
    let mut min = usize::MAX;
    for h in hits {
        ensure!(
            h.score.is_finite() && h.components.iter().flatten().all(|v| v.score.is_finite()),
            "invalid score"
        );
        let ch = idx.chunks.get(h.index).context("missing candidate")?;
        sources.insert(&ch.document);
        digests.insert(&ch.digest);
        total += ch.text.len();
        min = min.min(ch.text.len());
    }
    let top = &idx.chunks[hits[0].index].text;
    let overlap = terms(top)
        .collect::<BTreeSet<_>>()
        .intersection(&words)
        .count();
    x[9] = sources.len() as f64;
    x[10] = hits[0].score;
    x[11] = hits
        .get(1)
        .map_or(0., |v| (x[10] - v.score) / x[10].abs().max(1e-12));
    x[12] = hits.iter().map(|h| h.score).sum::<f64>() / x[8];
    x[13] = (hits.iter().map(|h| (h.score - x[12]).powi(2)).sum::<f64>() / x[8]).sqrt();
    x[15] = top.len() as f64 / room.max(1) as f64;
    x[16] = total as f64 / room.max(1) as f64;
    x[17] = min as f64;
    x[18] = 1. - digests.len() as f64 / x[8];
    x[19] = overlap as f64 / words.len().max(1) as f64;
    ensure!(x.iter().all(|v| v.is_finite()), "invalid features");
    Ok(x)
}
#[derive(Serialize)]
pub struct Advice {
    pub shadow: bool,
    pub decision: Decision,
    pub feature_ns: u128,
    pub eligibility_ns: u128,
    pub total_ns: u128,
    pub training: String,
}
pub struct Frozen {
    pub model: Artifact,
    pub shadow: bool,
}
impl Frozen {
    pub fn recommend(
        &self,
        idx: &Index,
        q: &str,
        hits: &[Hit],
        l: &Limits,
        b: Budget,
        mode: Mode,
    ) -> Result<Advice> {
        ensure!(
            mode == Mode::Lexical && idx.manifest.embedding.is_none(),
            "policy requires a lexical index without embeddings"
        );
        let start = Instant::now();
        let available = room(q, b, l)?;
        let eligible = mask(l, available, hits.len());
        let eligibility_ns = start.elapsed().as_nanos();
        let t = Instant::now();
        let x = features(idx, q, hits, available)?;
        let feature_ns = t.elapsed().as_nanos();
        let decision = self
            .model
            .ridge
            .decide(&x, eligible, Some(self.model.margin))?;
        Ok(Advice {
            shadow: self.shadow,
            decision,
            feature_ns,
            eligibility_ns,
            total_ns: start.elapsed().as_nanos(),
            training: self.model.train.clone(),
        })
    }
}
