use crate::tools::*;
use aether_core::Config;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Eq, PartialEq, Ord, PartialOrd)]
#[serde(rename_all = "snake_case")]
pub enum Intent {
    Arithmetic,
    Statistics,
    Extraction,
    Construction,
    Lookup,
    Explanation,
    Summarization,
    General,
    Hybrid,
    Search,
    Grounded,
    Unknown,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Policy {
    Deterministic,
    Direct,
    Hybrid,
    Search,
    Grounded,
    Clarify,
    Rejected,
}
#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Evidence {
    Explicit,
    Grammar,
    Schema,
    Ambiguous,
    Unsupported,
    Invalid,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Explicit {
    task: Tool,
    contract: Option<Contract>,
    #[serde(default)]
    explain: bool,
}
#[derive(Debug, Clone, Copy)]
pub struct TaskRequest<'a> {
    pub input: &'a str,
    pub structured: bool,
    pub deterministic_only: bool,
}
impl<'a> TaskRequest<'a> {
    pub fn text(input: &'a str) -> Self {
        Self {
            input,
            structured: false,
            deterministic_only: false,
        }
    }
}
#[derive(Debug, Serialize)]
pub struct Decision {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verification: Option<crate::agents::Options>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retrieval: Option<aether_retrieval::Mode>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub memory: bool,
    pub intent: Intent,
    pub policy: Policy,
    pub evidence: Evidence,
    pub rule: &'static str,
    pub reason: &'static str,
    pub required_tools: Vec<Intent>,
    pub expected_calls: u32,
    pub contract: Contract,
    pub deterministic_only: bool,
    pub fallback: Option<&'static str>,
    #[serde(skip)]
    pub(crate) prepared: Option<Prepared>,
}
impl Decision {
    pub fn accepted(&self) -> bool {
        !matches!(self.policy, Policy::Clarify | Policy::Rejected)
    }
}
pub(crate) fn decision(
    intent: Intent,
    policy: Policy,
    evidence: Evidence,
    rule: &'static str,
    reason: &'static str,
) -> Decision {
    Decision {
        verification: None,
        retrieval: None,
        memory: false,
        intent,
        policy,
        evidence,
        rule,
        reason,
        required_tools: vec![],
        expected_calls: u32::from(matches!(policy, Policy::Hybrid | Policy::Direct)),
        contract: Contract::PlainText,
        deterministic_only: false,
        fallback: (policy == Policy::Direct).then_some(reason),
        prepared: None,
    }
}
fn tool(
    t: Tool,
    contract: Option<Contract>,
    explain: bool,
    evidence: Evidence,
) -> Result<Decision> {
    let (kind, rule) = match &t {
        Tool::Arithmetic { .. } => (Intent::Arithmetic, "expression"),
        Tool::Statistics { .. } => (Intent::Statistics, "numeric_series"),
        Tool::Extract { .. } | Tool::Select { .. } => (Intent::Extraction, "field_selection"),
        Tool::Construct { .. } => (Intent::Construction, "typed_fields"),
        Tool::Lookup { .. } | Tool::Table { .. } => (Intent::Lookup, "exact_key"),
    };
    let (prepared, default) = t.prepare()?;
    let contract = contract.unwrap_or(default);
    ensure!(
        contract == default
            || matches!(
                (contract, default),
                (Contract::Decimal, Contract::Integer)
                    | (Contract::Integer, Contract::Decimal)
                    | (Contract::SingleIdentifier, Contract::PlainText)
                    | (Contract::JsonObject, Contract::StructuredStatistics)
            ),
        "incompatible output contract"
    );
    let mut d = if explain {
        decision(
            Intent::Hybrid,
            Policy::Hybrid,
            evidence,
            rule,
            "Compute evidence before requesting an explanation",
        )
    } else {
        decision(
            kind,
            Policy::Deterministic,
            evidence,
            rule,
            "Supported operation and complete operands",
        )
    };
    d.required_tools.push(kind);
    d.prepared = Some(prepared);
    d.contract = contract;
    Ok(d)
}
fn metric(name: &str) -> Option<Metric> {
    Some(match name.strip_prefix("the ").unwrap_or(name) {
        "count" => Metric::Count,
        "sum" => Metric::Sum,
        "mean" | "average" | "arithmetic mean" => Metric::Mean,
        "median" => Metric::Median,
        "min" | "minimum" => Metric::Minimum,
        "max" | "maximum" => Metric::Maximum,
        "population variance" => Metric::PopulationVariance,
        "sample variance" => Metric::SampleVariance,
        "population standard deviation" | "standard deviation" => Metric::PopulationStdDev,
        "sample standard deviation" => Metric::SampleStdDev,
        "statistics" | "descriptive statistics" => Metric::All,
        "mean and standard deviation" => Metric::MeanAndStdDev,
        _ => return None,
    })
}
fn label(s: &str) -> Result<String> {
    let parts = s.split_whitespace().collect::<Vec<_>>();
    ensure!(
        !parts.is_empty() && parts.iter().all(|p| identifier(p)),
        "invalid label"
    );
    Ok(parts.join(" ").to_ascii_lowercase())
}
fn labelled(source: &str, field: &str) -> Result<Decision> {
    let mut fields = Fields::default();
    for pair in source
        .split(['.', ';', '\n'])
        .filter(|v| !v.trim().is_empty())
    {
        let (k, v) = pair.split_once(':').context("missing label")?;
        ensure!(identifier(v.trim()), "invalid labelled value");
        fields.insert(label(k)?, json!(v.trim()))?;
    }
    tool(
        Tool::Extract {
            fields,
            field: label(field)?,
        },
        Some(Contract::SingleIdentifier),
        false,
        Evidence::Schema,
    )
}
fn lines(source: &str, key: &str) -> Result<Decision> {
    let mut entries = Fields::default();
    for line in source.lines() {
        let (lhs, rest) = line
            .trim()
            .trim_end_matches('.')
            .split_once(':')
            .context("invalid line")?;
        let (code, shift) = rest.split_once(',').context("missing shift")?;
        let station = lhs.to_ascii_lowercase();
        let id = station
            .strip_prefix("station ")
            .context("missing station")?
            .trim();
        ensure!(
            identifier(id) && identifier(code.trim()) && identifier(shift.trim()),
            "invalid station schema"
        );
        entries.insert(id.into(), json!(code.trim()))?;
    }
    tool(
        Tool::Lookup {
            entries,
            key: key.trim().to_ascii_lowercase(),
        },
        Some(Contract::SingleIdentifier),
        false,
        Evidence::Schema,
    )
}
// serde_json can turn out-of-range integer tokens into rounded floats.
// Check their lexical range before deserializing, ignoring quoted data.
fn checked_json<T: serde::de::DeserializeOwned>(raw: &str) -> Result<T> {
    let mut bytes = raw.bytes().enumerate().peekable();
    while let Some((start, c)) = bytes.next() {
        match c {
            b'"' => {
                while let Some((_, ch)) = bytes.next() {
                    match ch {
                        b'\\' => {
                            bytes.next();
                        }
                        b'"' => break,
                        _ => {}
                    }
                }
            }
            b'-' | b'0'..=b'9' => {
                while bytes
                    .next_if(|(_, ch)| matches!(ch, b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-'))
                    .is_some()
                {}
                let token = &raw[start..bytes.peek().map_or(raw.len(), |&(i, _)| i)];
                if !token.contains(['.', 'e', 'E']) {
                    if c == b'-' {
                        token.parse::<i64>()?;
                    } else {
                        token.parse::<u64>()?;
                    }
                }
            }
            _ => {}
        }
    }
    Ok(serde_json::from_str(raw)?)
}

fn unspecified_choice(question: &str) -> bool {
    let Some(rest) = ["what ", "which one ", "which "]
        .into_iter()
        .find_map(|prefix| question.strip_prefix(prefix))
    else {
        return false;
    };
    let mut words = rest.split_whitespace();
    matches!(words.next(), Some("should" | "do" | "can"))
        && matches!(words.next(), Some("i" | "we"))
        && matches!(words.next(), Some("choose" | "pick" | "select"))
        && words.next().is_none()
}

fn natural(raw: &str) -> Result<Decision> {
    let text = raw.trim();
    ensure!(!text.is_empty() && !text.contains('\0'), "empty request");
    let text = text
        .strip_suffix('.')
        .or_else(|| text.strip_suffix('?'))
        .unwrap_or(text);
    let lower = text.to_ascii_lowercase();
    if lower.starts_with("explain ") {
        return Ok(decision(
            Intent::Explanation,
            Policy::Direct,
            Evidence::Grammar,
            "explain",
            "Explanation requires language generation",
        ));
    }
    if lower.starts_with("summarize ") || lower.starts_with("summarise ") {
        return Ok(decision(
            Intent::Summarization,
            Policy::Direct,
            Evidence::Grammar,
            "summarize",
            "Summarization requires language generation",
        ));
    }
    if let Some((source, key)) = lower.rsplit_once("return the dispatch code for station ")
        && source.trim_start().starts_with("station ")
    {
        return lines(text[..source.len()].trim(), key);
    }
    if let Some((instruction, source)) = lower.split_once('.')
        && source.contains(':')
        && let Some(field) = instruction.strip_prefix("return only the ").or_else(|| {
            instruction
                .strip_prefix("return the ")?
                .strip_suffix(" only")
        })
    {
        // Match case-insensitively but preserve the original identifier spelling.
        return labelled(&text[instruction.len() + 1..], field);
    }
    if let Some((source, field)) = lower.rsplit_once("return only the ")
        && source.contains(':')
        && source.trim_end().ends_with(['.', ';'])
    {
        return labelled(&text[..source.len()], field);
    }
    if lower.starts_with("extract pairs from ")
        && !text["extract pairs from ".len()..]
            .trim_start()
            .starts_with('{')
    {
        let mut fields = Fields::default();
        for part in text["extract pairs from ".len()..].split(';') {
            let (k, v) = part.split_once('=').context("missing pair")?;
            ensure!(
                identifier(k.trim()) && identifier(v.trim()),
                "unsupported pair"
            );
            fields.insert(k.trim().into(), json!(v.trim()))?;
        }
        let fields_to_keep = fields.0.keys().cloned().collect();
        return tool(
            Tool::Select {
                fields,
                fields_to_keep,
            },
            None,
            false,
            Evidence::Schema,
        );
    }
    for prefix in ["construct json ", "select ", "extract ", "lookup "] {
        if let Some(body) = lower.strip_prefix(prefix) {
            let (arg, offset) = if prefix == "construct json " {
                ("", prefix.len())
            } else {
                let (arg, data) = body
                    .split_once(" from ")
                    .context("expected field and object")?;
                (
                    text[prefix.len()..prefix.len() + arg.len()].trim(),
                    text.len() - data.len(),
                )
            };
            let fields: Fields = checked_json(&text[offset..])?;
            let t = match prefix {
                "construct json " => Tool::Construct { fields },
                "select " => Tool::Select {
                    fields,
                    fields_to_keep: arg.split(',').map(|s| s.trim().into()).collect(),
                },
                "extract " => Tool::Extract {
                    fields,
                    field: arg.into(),
                },
                _ => Tool::Lookup {
                    entries: fields,
                    key: arg.into(),
                },
            };
            return tool(t, None, false, Evidence::Schema);
        }
    }
    let normalized = lower.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut s = normalized.as_str();
    let clarify = || {
        decision(
            Intent::Unknown,
            Policy::Clarify,
            Evidence::Ambiguous,
            "unclear",
            "Specify an operation and its operands",
        )
    };
    if unspecified_choice(s) {
        return Ok(decision(
            Intent::Unknown,
            Policy::Clarify,
            Evidence::Ambiguous,
            "missing_options",
            "Specify the options and what matters for the choice",
        ));
    }
    if s.is_empty()
        || matches!(
            s,
            "calculate"
                | "compute"
                | "evaluate"
                | "help"
                | "explain"
                | "summarize"
                | "find"
                | "do it"
                | "what about this"
                | "which one"
                | "decide"
                | "more"
                | "fix it"
                | "it"
                | "this"
        )
        || s.chars().all(|c| !c.is_alphabetic())
        || s.contains(" or ") && s.contains('[')
    {
        return Ok(clarify());
    }
    if let Some(body) = ["calculate ", "compute ", "evaluate ", "find ", "what is "]
        .iter()
        .find_map(|p| s.strip_prefix(p))
    {
        let mut explain = false;
        s = body;
        for suffix in [
            " and explain it",
            " and explain the result",
            " and explain what they indicate",
            " and explain why",
        ] {
            if let Some(expr) = s.strip_suffix(suffix) {
                s = expr;
                explain = true;
                break;
            }
        }
        if let Some((name, list)) = s.split_once(" of ")
            && let Some(metric) = metric(name)
        {
            if !list.starts_with('[') {
                return Ok(clarify());
            }
            let values = serde_json::from_str::<Vec<f64>>(list)?;
            return tool(
                Tool::Statistics { values, metric },
                None,
                explain,
                Evidence::Grammar,
            );
        }
        let (s, contract) = match s.strip_suffix(". return only the integer") {
            Some(v) => (v, Some(Contract::Integer)),
            None => (s, None),
        };
        if let Some(pair) = s
            .strip_prefix("the ")
            .unwrap_or(s)
            .strip_prefix("product of ")
            && let Some((left, right)) = pair.split_once(" and ")
            && [left, right].iter().all(|v| {
                let digits = v.strip_prefix('-').unwrap_or(v);
                !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit() || b == b'.')
            })
        {
            return tool(
                Tool::Arithmetic {
                    expression: format!("{left} * {right}"),
                },
                contract,
                explain,
                Evidence::Grammar,
            );
        }
        let expr = s
            .replace(" divided by ", " / ")
            .replace(" multiplied by ", " * ")
            .replace(" times ", " * ")
            .replace(" plus ", " + ")
            .replace(" minus ", " - ");
        if expr
            .chars()
            .all(|c| c.is_ascii_digit() || " .+-*/()".contains(c))
        {
            return tool(
                Tool::Arithmetic { expression: expr },
                contract,
                explain,
                Evidence::Grammar,
            );
        }
        if !normalized.starts_with("what is ") && !normalized.starts_with("find ") {
            return Ok(clarify());
        }
    }
    Ok(decision(
        Intent::General,
        Policy::Direct,
        Evidence::Unsupported,
        "language",
        "No complete deterministic grammar matched",
    ))
}
pub fn route(q: TaskRequest<'_>, c: &Config) -> Decision {
    let mut d = if q.input.len() > c.graph.max_input_bytes {
        decision(
            Intent::Unknown,
            Policy::Rejected,
            Evidence::Invalid,
            "input_limit",
            "Input byte limit exceeded",
        )
    } else {
        let parsed = if q.structured {
            checked_json::<Explicit>(q.input)
                .and_then(|x| tool(x.task, x.contract, x.explain, Evidence::Explicit))
        } else {
            natural(q.input)
        };
        parsed.unwrap_or_else(|_| {
            decision(
                Intent::Unknown,
                Policy::Rejected,
                Evidence::Invalid,
                "invalid",
                "Malformed operands, fields or contract",
            )
        })
    };
    d.deterministic_only = q.deterministic_only;
    if d.expected_calls > 0 && q.deterministic_only {
        d.policy = Policy::Rejected;
        d.expected_calls = 0;
        d.reason = "Inference forbidden by deterministic-only policy";
    }
    d
}
