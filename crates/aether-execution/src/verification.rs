//! Closed-world grammar for individual structured assertions, never general entailment.
use aether_retrieval as ir;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

pub const VERSION: &str = "structured-1";
#[derive(Clone, Debug, Deserialize, Serialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Source {
    pub label: String,
    pub text: String,
    pub version: String,
    pub expected_version: String,
    pub scope: String,
    pub stale: bool,
}
#[derive(Clone, Debug, Deserialize, Serialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Candidate {
    pub question: String,
    pub answer: String,
    pub evidence: Vec<Source>,
    pub scope: String,
    pub contract: Kind,
    pub state: Completion,
    pub abs_tol: f64,
    pub rel_tol: f64,
    pub project: bool,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Completion {
    #[default]
    Complete,
    Truncated,
    Failed,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Auto,
    Integer,
    Decimal,
    Identifier,
    Boolean,
    Span,
    Json,
}
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub enum Finding {
    Supported,
    Contradicted,
    InsufficientEvidence,
    ConflictingEvidence,
    Unverifiable,
    InvalidFormat,
    InvalidCitation,
    IncompleteGeneration,
    ExecutionFailure,
}
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub enum Disposition {
    Accept,
    AcceptWithQualification,
    Abstain,
    Reject,
    ReturnPartial,
}
#[derive(Debug, Serialize, Clone)]
pub struct Claim {
    pub key: String,
    pub value: String,
    pub kind: Kind,
    pub span: [usize; 2],
    pub method: &'static str,
}
#[derive(Debug, Serialize, Clone)]
pub struct Binding {
    pub label: String,
    pub version: String,
    pub span: [usize; 2],
    pub relation: &'static str,
    pub method: &'static str,
}
#[derive(Debug, Serialize, Clone)]
pub struct Report {
    pub state: Completion,
    pub raw: String,
    pub claim: Option<Claim>,
    pub format_valid: bool,
    pub syntax_valid: bool,
    pub references_valid: bool,
    pub cited: Vec<String>,
    pub invalid: Vec<String>,
    pub covered: bool,
    pub relevant: bool,
    pub cited_support: bool,
    pub bindings: Vec<Binding>,
    pub factual: Finding,
    pub outcome: Finding,
    pub disposition: Disposition,
    pub projection: Option<String>,
    pub accepted: Option<String>,
    pub candidate_hash: String,
    pub evidence_hash: String,
    pub rule: &'static str,
    pub duration_ns: u128,
}
impl Source {
    pub fn current(&self, scope: &str) -> bool {
        !self.stale
            && (self.expected_version.is_empty() || self.version == self.expected_version)
            && self.scope == scope
            && (!self.label.starts_with("[M") || !scope.is_empty())
    }
}
fn label_ok(l: &str) -> bool {
    let Some(n) = l
        .strip_prefix("[S")
        .or_else(|| l.strip_prefix("[M"))
        .and_then(|s| s.strip_suffix(']'))
    else {
        return false;
    };
    !n.starts_with('0') && n.bytes().all(|b| b.is_ascii_digit()) && n.parse::<u32>().is_ok()
}
fn key(q: &str) -> Option<String> {
    let q = q
        .trim()
        .split_once("? If conflicting return UNKNOWN.")
        .filter(|(_, suffix)| suffix.is_empty())
        .map_or(q.trim(), |(q, _)| q)
        .trim_end_matches('?');
    if (q.ends_with(" code") || q.ends_with(" color") || q.ends_with(" key"))
        && !q.starts_with("What ")
        && !q.starts_with("Lookup ")
        && !q.contains(" and ")
    {
        return Some(q.into());
    }
    if let Some(name) = q
        .strip_prefix("Which port does ")
        .and_then(|x| x.strip_suffix(" use"))
    {
        return Some(format!("{name} port"));
    }
    let q = q
        .strip_prefix("What is the ")
        .or_else(|| q.strip_prefix("What is "))
        .or_else(|| q.strip_prefix("Lookup "))?;
    if q.contains(" and ") || q.contains(" or ") || q.is_empty() {
        return None;
    }
    if let Some((k, s)) = q.split_once(" of ").or_else(|| q.split_once(" for ")) {
        return Some(format!("{s} {k}"));
    }
    if let Some((k, s)) = q.split_once(" at ") {
        return Some(format!("{s} {k}"));
    }
    Some(q.into())
}
fn assignment<'a>(line: &'a str, site: Option<&str>) -> Option<(String, &'a str)> {
    let l = line.trim().trim_end_matches('.');
    if let Some((s, v)) = l.split_once(" uses port ") {
        return Some((format!("{s} port"), v));
    }
    if let Some((s, v)) = l.split_once(" requires maintenance after ") {
        return Some((format!("{s} service interval"), v));
    }
    let (k, v) = l.split_once('=').or_else(|| l.split_once(" is "))?;
    let k = k.trim().strip_prefix("The ").unwrap_or(k.trim());
    let key = if let Some((attr, name)) = k.split_once(" for ") {
        format!("{name} {attr}")
    } else if let Some(site) = site {
        format!("{site} {k}")
    } else {
        k.to_string()
    };
    Some((key, v.trim()))
}
fn same_key(a: &str, b: &str) -> bool {
    a == b
        || a.split_once(' ')
            .zip(b.split_once(' '))
            .is_some_and(|((x, u), (y, v))| {
                x == y
                    && u.split_whitespace().count() == v.split_whitespace().count()
                    && u.split_whitespace()
                        .zip(v.split_whitespace())
                        .all(|(a, b)| {
                            a == b
                                || (a.bytes().all(|c| c.is_ascii_alphabetic())
                                    && a.eq_ignore_ascii_case(b))
                        })
            })
}
fn decimal(s: &str) -> Option<(i128, i128)> {
    let (a, b) = s.split_once('.').unwrap_or((s, ""));
    if a.trim_start_matches('-').is_empty()
        || !a
            .strip_prefix('-')
            .unwrap_or(a)
            .bytes()
            .all(|c| c.is_ascii_digit())
        || b.len() > 12
        || !b.bytes().all(|c| c.is_ascii_digit())
        || s.ends_with('.')
    {
        return None;
    }
    Some((
        format!("{a}{b}").parse().ok()?,
        10_i128.checked_pow(b.len() as u32)?,
    ))
}
fn unit(u: &str) -> Option<(&'static str, i128)> {
    Some(match u {
        "ms" | "millisecond" | "milliseconds" => ("time", 1),
        "s" | "second" | "seconds" => ("time", 1000),
        "minute" | "minutes" => ("time", 60000),
        "hour" | "hours" => ("time", 3600000),
        "kg" => ("mass", 1000),
        "g" => ("mass", 1),
        "" => ("scalar", 1),
        _ => return None,
    })
}
fn classify(v: &str, k: Kind) -> Option<Kind> {
    if v.is_empty() || v.len() > 512 {
        return None;
    }
    let (n, u) = v.split_once(' ').unwrap_or((v, ""));
    if k == Kind::Span {
        return Some(k);
    }
    if k == Kind::Identifier {
        return crate::tools::identifier(v).then_some(k);
    }
    if matches!(v, "true" | "false") {
        return matches!(k, Kind::Boolean | Kind::Auto).then_some(Kind::Boolean);
    }
    if decimal(n).is_some() && (u.is_empty() || u.bytes().all(|c| c.is_ascii_alphabetic())) {
        return match k {
            Kind::Auto => Some(if n.contains('.') {
                Kind::Decimal
            } else {
                Kind::Integer
            }),
            Kind::Integer if !n.contains('.') => Some(k),
            Kind::Decimal => Some(k),
            _ => None,
        };
    }
    (k == Kind::Auto
        && crate::tools::identifier(v)
        && v.bytes().any(|c| c.is_ascii_alphabetic())
        && !matches!(
            v.to_ascii_lowercase().as_str(),
            "nan" | "inf" | "infinity" | "unknown"
        ))
    .then_some(Kind::Identifier)
}
fn compare(a: &str, b: &str, k: Kind, c: &Candidate) -> &'static str {
    if matches!(k, Kind::Identifier | Kind::Boolean | Kind::Span) {
        return if a == b { "match" } else { "value_mismatch" };
    }
    let (x, u) = a.split_once(' ').unwrap_or((a, ""));
    let (y, v) = b.split_once(' ').unwrap_or((b, ""));
    let (Some((m, p)), Some((n, q))) = (decimal(x), decimal(y)) else {
        return "ambiguous_measurement";
    };
    if u.is_empty() != v.is_empty() {
        return "missing_unit";
    }
    let (Some((d, f)), Some((e, g))) = (unit(u), unit(v)) else {
        return "unsupported_conversion";
    };
    if d != e {
        return "unit_mismatch";
    }
    let (Some(l), Some(r)) = (
        m.checked_mul(q).and_then(|i| i.checked_mul(f)),
        n.checked_mul(p).and_then(|i| i.checked_mul(g)),
    ) else {
        return "overflow";
    };
    if l == r {
        return "match";
    }
    if k == Kind::Decimal && (c.abs_tol > 0. || c.rel_tol > 0.) {
        let scale = (p * q) as f64 * f as f64;
        let (a, b) = (l as f64 / scale, r as f64 / scale);
        if (a - b).abs() <= c.abs_tol.max(c.rel_tol * a.abs().max(b.abs())) {
            return "match";
        }
    }
    "value_mismatch"
}
fn scalar(s: &str, key: &str) -> Option<String> {
    let obj: Value = serde_json::from_str(s).ok()?;
    if obj.as_object()?.len() != 1 || s.matches(':').count() != 1 {
        return None;
    }
    let v = obj.get(key)?;
    if v.is_object() || v.is_array() || v.is_null() {
        return None;
    }
    Some(
        v.as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| v.to_string()),
    )
}
fn extract(c: &Candidate, key: &str, body: &str) -> Option<Claim> {
    if body == "UNKNOWN" {
        return None;
    }
    let (value, method, k) = if c.contract == Kind::Json {
        (scalar(body, key)?, "json", Kind::Auto)
    } else if let Some((a, b)) = body.split_once('=') {
        if a.trim() != key {
            return None;
        }
        (b.trim().to_owned(), "assignment", c.contract)
    } else if let Some(x) = body
        .strip_prefix("The requested ")
        .and_then(|x| x.split_once(" is "))
    {
        if !matches!(c.contract, Kind::Auto | Kind::Identifier)
            || !(key == x.0 || key.ends_with(&format!(" {}", x.0)))
            || !crate::tools::identifier(x.1.trim_end_matches('.'))
        {
            return None;
        }
        (
            x.1.trim_end_matches('.').to_string(),
            "projection",
            Kind::Identifier,
        )
    } else {
        (body.into(), "scalar", c.contract)
    };
    let kind = classify(&value, k)?;
    if method == "projection"
        && (!value.bytes().any(|x| x.is_ascii_digit())
            || !value.bytes().any(|x| x.is_ascii_alphabetic()))
    {
        return None;
    }
    let i = c.answer.len() - c.answer.trim_start().len() + body.rfind(&value)?;
    Some(Claim {
        key: key.to_string(),
        span: [i, i + value.len()],
        value,
        kind,
        method,
    })
}

fn statements(text: &str) -> Vec<(usize, &str)> {
    let mut out = vec![];
    let mut start = 0;
    for (i, ch) in text.char_indices() {
        if ch == '\n' || ch == ';' || (ch == '.' && text[i + 1..].starts_with(char::is_whitespace))
        {
            out.push((start, &text[start..i]));
            start = i + 1;
        }
    }
    out.push((start, &text[start..]));
    out
}
fn facts(s: &Source, k: &str) -> Vec<(String, [usize; 2])> {
    let mut result = vec![];
    let site = s
        .text
        .lines()
        .next()
        .and_then(|x| x.strip_prefix("# "))
        .and_then(|x| x.strip_suffix(" field log"));
    for (start, line) in statements(&s.text) {
        let value = if line.trim_start().starts_with('{') {
            scalar(line, k)
        } else if let Some((a, b)) = assignment(line, site)
            && same_key(&a, k)
        {
            Some(b.to_string())
        } else {
            None
        };
        if let Some(v) = value {
            result.push((v, [start, start + line.len()]))
        }
    }
    result
}
pub fn applicable(question: &str, text: &str) -> bool {
    key(question).is_some_and(|k| {
        !facts(
            &Source {
                text: text.into(),
                ..Default::default()
            },
            &k,
        )
        .is_empty()
    })
}
pub fn verify(c: &Candidate) -> Result<Report> {
    use Finding::*;
    let start = std::time::Instant::now();
    ensure!(
        c.answer.len() <= 8192
            && c.question.len() <= 8192
            && c.evidence.len() <= 32
            && c.evidence.iter().map(|s| s.text.len()).sum::<usize>() <= 65536,
        "verification limit"
    );
    ensure!(
        c.abs_tol.is_finite()
            && c.rel_tol.is_finite()
            && c.abs_tol >= 0.
            && (0.0..1.).contains(&c.rel_tol),
        "invalid tolerance"
    );
    let mut labels = BTreeSet::new();
    for s in &c.evidence {
        ensure!(
            label_ok(&s.label) && labels.insert(s.label.as_str()) && s.version.len() <= 256,
            "invalid evidence map"
        )
    }
    let raw = c.answer.trim();
    let (body, tail) = raw.split_at(raw.find('[').unwrap_or(raw.len()));
    let body = body.trim();
    let mut syntax = !body.contains(']');
    let mut rest = tail;
    let mut cited = vec![];
    let mut invalid = vec![];
    while !rest.is_empty() {
        let Some((l, r)) = rest.split_once(']') else {
            syntax = false;
            break;
        };
        let label = format!("{l}]");
        if !label_ok(&label) {
            syntax = false;
            invalid.push(label);
            break;
        }
        if c.evidence
            .iter()
            .any(|x| x.label == label && x.current(&c.scope))
        {
            cited.push(label)
        } else {
            invalid.push(label)
        }
        rest = r.trim_start();
        ensure!(cited.len() + invalid.len() <= 32, "citation limit")
    }
    let references_valid = syntax && invalid.is_empty();
    let covered = !cited.is_empty();
    let target = key(&c.question);
    let claim = target.as_ref().and_then(|k| extract(c, k, body));
    let format_valid = if body == "UNKNOWN" {
        tail.is_empty()
    } else {
        claim.as_ref().is_some_and(|x| x.method != "projection")
    };
    let mut bindings = vec![];
    let mut conflict = false;
    let mut baseline: Option<(String, Kind)> = None;
    let mut uncertain = false;
    if let Some(k) = &target {
        for s in c.evidence.iter().filter(|s| s.current(&c.scope)) {
            for (fact, span) in facts(s, k) {
                ensure!(bindings.len() < 128, "assertion limit");
                let neg = fact.strip_prefix("not ");
                let v = neg.unwrap_or(&fact);
                let kind = claim.as_ref().map_or(c.contract, |a| a.kind);
                let kind = if kind == Kind::Json { Kind::Auto } else { kind };
                let classification = classify(v, kind).or_else(|| classify(v, Kind::Auto));
                if neg.is_none()
                    && let Some(t) = classification
                {
                    if let Some((prev, pk)) = &baseline {
                        match compare(prev, v, *pk, c) {
                            "value_mismatch" => conflict = true,
                            "match" => {}
                            _ => uncertain = true,
                        }
                    } else {
                        baseline = Some((v.to_owned(), t))
                    }
                }
                let relation = if let Some(a) = &claim {
                    let cmp = compare(&a.value, v, a.kind, c);
                    if neg.is_some() {
                        if cmp == "match" {
                            "negation"
                        } else {
                            "excluded_other"
                        }
                    } else if classification.is_none() {
                        "ambiguous_measurement"
                    } else {
                        cmp
                    }
                } else {
                    "no_claim"
                };
                if matches!(
                    relation,
                    "ambiguous_measurement" | "unsupported_conversion" | "overflow"
                ) {
                    uncertain = true
                }
                bindings.push(Binding {
                    label: s.label.clone(),
                    version: s.version.clone(),
                    span,
                    relation,
                    method: "exact_key",
                })
            }
        }
    }
    let has = |r: &str| bindings.iter().any(|x| x.relation == r);
    let matched = has("match");
    conflict |= matched && has("negation");
    let relevant = covered && cited.iter().all(|l| bindings.iter().any(|b| &b.label == l));
    let cited_support = references_valid
        && covered
        && cited.iter().all(|l| {
            bindings
                .iter()
                .any(|b| &b.label == l && b.relation == "match")
        });
    let factual = if conflict {
        ConflictingEvidence
    } else if claim.is_none() || uncertain {
        Unverifiable
    } else if has("negation") || has("value_mismatch") || has("unit_mismatch") {
        Contradicted
    } else if has("missing_unit") || !matched {
        InsufficientEvidence
    } else {
        Supported
    };
    let outcome = match c.state {
        Completion::Failed => ExecutionFailure,
        Completion::Truncated => IncompleteGeneration,
        _ if !references_valid => InvalidCitation,
        _ if conflict => ConflictingEvidence,
        _ if claim.is_some() && !format_valid => InvalidFormat,
        _ if factual == Supported && !cited_support => InvalidCitation,
        _ => factual,
    };
    let projection = claim
        .as_ref()
        .filter(|x| {
            c.project
                && x.method == "projection"
                && outcome == InvalidFormat
                && factual == Supported
                && cited_support
                && cited.len() == 1
        })
        .map(|x| x.value.clone());
    let accepted = if outcome == Supported {
        claim.as_ref().map(|a| a.value.clone())
    } else {
        projection.clone()
    };
    let disposition = match outcome {
        Supported => Disposition::Accept,
        IncompleteGeneration => Disposition::ReturnPartial,
        _ if projection.is_some() => Disposition::AcceptWithQualification,
        ExecutionFailure | Contradicted | InvalidCitation | InvalidFormat => Disposition::Reject,
        _ => Disposition::Abstain,
    };
    Ok(Report {
        state: c.state,
        raw: c.answer.clone(),
        claim,
        format_valid,
        syntax_valid: syntax,
        references_valid,
        cited,
        invalid,
        covered,
        relevant,
        cited_support,
        bindings,
        factual,
        outcome,
        disposition,
        projection,
        accepted,
        candidate_hash: ir::hash(&c.answer),
        evidence_hash: ir::hash(serde_json::to_vec(&c.evidence)?),
        rule: VERSION,
        duration_ns: start.elapsed().as_nanos(),
    })
}
pub fn grounded(q: &str, a: &str, ev: &[ir::Evidence], project: bool) -> Candidate {
    Candidate {
        question: q.into(),
        answer: a.into(),
        project,
        evidence: ev
            .iter()
            .map(|e| Source {
                label: e.citation.clone(),
                text: e.chunk.text.clone(),
                version: e.chunk.version.clone(),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }
}

pub fn recover_value(c: &Candidate) -> Option<Report> {
    let k = key(&c.question)?;
    for s in &c.evidence {
        for (fact, _) in facts(s, &k) {
            if !s.current(&c.scope)
                || fact.starts_with("not ")
                || classify(&fact, c.contract).is_none()
            {
                continue;
            }
            let mut next = c.clone();
            next.answer = format!("{fact} {}", s.label);
            next.project = false;
            let checked = verify(&next).ok()?;
            if checked.outcome == Finding::Supported {
                return Some(checked);
            }
        }
    }
    None
}
