//! Exact diagnostic for path labels. A feasible witness never needs an
//! irrelevant chunk or two chunks from one required path. Removing them
//! cannot increase raw bytes, JSON label lengths or framing.
use super::*;
use data::Sample;
use ir::{Evidence, Hit, Index, Limits};

pub(super) struct Probe {
    pub corpus: bool,
    pub retrieved: bool,
    pub witness: Option<Vec<Evidence>>,
    pub reason: Option<&'static str>,
    pub min_prompt: Option<usize>,
}
impl Probe {
    pub fn stage(&self, any: bool, selected: bool) -> &'static str {
        if !self.corpus {
            "corpus"
        } else if !self.retrieved {
            "retrieval"
        } else if self.witness.is_none() {
            "infeasible"
        } else if !any {
            "selector"
        } else if !selected {
            "policy"
        } else {
            "complete"
        }
    }
}
pub(super) fn probe(idx: &Index, hits: &[Hit], s: &Sample, l: &Limits) -> Result<Option<Probe>> {
    if s.target == Target::Unsupported {
        return Ok(None);
    }
    ensure!(
        hits.len() <= 20 && l.top_k <= 5,
        "exact oracle bound exceeded"
    );
    let mut p = Probe {
        corpus: false,
        retrieved: false,
        witness: None,
        reason: Some("annotation"),
        min_prompt: None,
    };
    let paths = s.required.iter().collect::<BTreeSet<_>>();
    if paths.len() != s.required.len()
        || paths.is_empty()
        || (s.target == Target::Conflict && paths.len() < 2)
        || paths
            .iter()
            .any(|path| !idx.chunks.iter().any(|c| &c.path == *path))
    {
        return Ok(Some(p));
    }
    p.corpus = true;
    let valid = hits
        .iter()
        .take(l.candidates)
        .filter(|h| paths.contains(&idx.chunks[h.index].path))
        .collect::<Vec<_>>();
    p.retrieved = paths
        .iter()
        .all(|path| valid.iter().any(|h| idx.chunks[h.index].path == **path));
    if !p.retrieved {
        p.reason = Some("missing_path");
        return Ok(Some(p));
    }
    if paths.len() > l.top_k {
        p.reason = Some("count");
        return Ok(Some(p));
    }
    p.reason = Some("source_overlap_or_duplicate");
    let allowance = data::budget(s).allowance()?;
    // Iterate only combinations with the required cardinality (Gosper's successor).
    let mut mask = (1u32 << paths.len()) - 1;
    while mask < 1 << valid.len() {
        let subset = valid
            .iter()
            .enumerate()
            .filter(|(i, _)| mask & (1 << i) != 0)
            .map(|(_, h)| (*h).clone())
            .collect::<Vec<_>>();
        let low = mask.isolate_lowest_one();
        let sum = mask + low;
        mask = sum | (((mask ^ sum) >> 2) / low);
        if !paths
            .iter()
            .all(|path| subset.iter().any(|h| idx.chunks[h.index].path == **path))
        {
            continue;
        }
        let mut relaxed = l.clone();
        relaxed.evidence_bytes = 1048576;
        let ev = idx.select(&subset, &relaxed)?;
        if ev.len() != paths.len() {
            continue;
        }
        idx.verify(&ev)?;
        let len = context::render(&s.query, &ev, &[], Default::default()).len();
        if ev.iter().map(|e| e.chunk.text.len()).sum::<usize>() > l.evidence_bytes {
            if p.min_prompt.is_none() {
                p.reason = Some("raw_bytes")
            }
            continue;
        }
        p.min_prompt = Some(p.min_prompt.unwrap_or(len).min(len));
        if len > allowance {
            p.reason = Some("rendered_bytes");
            continue;
        }
        p.witness = Some(ev);
        p.reason = None;
        break;
    }
    Ok(Some(p))
}
pub fn diagnose(p: Option<&Probe>, any: bool, selected: bool) -> Value {
    match p {
        Some(p) => {
            json!({"corpus":p.corpus,"retrieved":p.retrieved,"feasible":p.witness.is_some(),"any_complete":any,"selected":selected,"stage":p.stage(any,selected),"reason":p.reason,"witness_prompt":p.min_prompt})
        }
        None => json!({"stage":"unsupported"}),
    }
}
