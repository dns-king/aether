//! Capabilities are closed over graph operations. No agent receives a shell or a writable store.
use crate::{
    Op, Trace,
    tools::{Metric, Prepared, Tool},
};
use serde::Serialize;
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Coordinator,
    Retrieval,
    Context,
    Computation,
    Reasoning,
    Verification,
    Memory,
}
pub const ROLES: [Role; 7] = [
    Role::Coordinator,
    Role::Retrieval,
    Role::Context,
    Role::Computation,
    Role::Reasoning,
    Role::Verification,
    Role::Memory,
];
#[derive(Debug, Clone, Copy, Serialize, Default)]
pub struct Options {
    pub project: bool,
    pub expand: bool,
    pub regenerate: bool,
}
impl Role {
    pub fn owner(op: Op) -> Self {
        use Op::*;
        match op {
            Input | EvidenceResult | Collect | Assemble => Self::Coordinator,
            Acquire | SelectCorpus | Retrieve(_) | FuseRanks => Self::Retrieval,
            SelectEvidence | Expand => Self::Context,
            Compute(_) => Self::Computation,
            Explain | Infer | GenerateGrounded | Regenerate => Self::Reasoning,
            CheckGrounded | Validate(_) | ValidateCitations | Audit => Self::Verification,
            RetrieveMemory => Self::Memory,
        }
    }
    pub fn permits(self, op: Op) -> bool {
        Self::owner(op) == self
    }
    pub fn describe(self) -> Value {
        let (input, output, tools) = match self {
            Self::Coordinator => (
                "request",
                "validated graph or final result",
                "route, assemble",
            ),
            Self::Retrieval => ("selected corpus", "ranked hits", "component search, fusion"),
            Self::Context => (
                "ranking and optional scoped records",
                "bounded evidence",
                "select, fit, expand once",
            ),
            Self::Computation => (
                "prepared tool",
                "computed value",
                "arithmetic, statistics, fields, lookup",
            ),
            Self::Reasoning => (
                "prompt",
                "candidate",
                "one shared backend, optional single regeneration",
            ),
            Self::Verification => (
                "candidate and evidence or computed value",
                "verification report",
                "contract, bindings, invariants",
            ),
            Self::Memory => (
                "explicit scope",
                "eligible records",
                "lookup and reference validation",
            ),
        };
        json!({"role":self,"input":input,"output":output,"tools":tools,"generation":self==Self::Reasoning,"memory_read":self==Self::Memory,"persistent_write":false,"limits":"request graph, session and resource limits"})
    }
}
pub(crate) fn summary(t: &Trace, output: Option<&Value>, c: &Config) -> Value {
    let data = output.unwrap_or(&Value::Null);
    let report = &data["verification"];
    let duration = |op| {
        t.steps
            .iter()
            .filter(|s| s.node.op == op)
            .map(|s| s.duration_ns)
            .sum::<u64>()
    };
    let check = duration(Op::CheckGrounded) + duration(Op::Audit);
    json!({
    "model":(t.calls>0).then_some(&c.inference.model),
    "index_generation":data["index_generation"],"ranking_hash":data["ranking_hash"],
    "embedding_calls":t.retrieval.as_ref().map_or(0,|r|r.embedding_calls),
    "generation_ns":duration(Op::GenerateGrounded)+duration(Op::Infer)+duration(Op::Explain)+duration(Op::Regenerate),
    "verification_nodes_ns":check,"expansion_ns":duration(Op::Expand),
    "claim_count":usize::from(!report["claim"].is_null()),"factual":report["factual"],
    "citation_valid":report["references_valid"],"citation_support":report["cited_support"],
    "outcome":report["outcome"],"disposition":report.get("disposition").unwrap_or(&data["disposition"]),
    "recovery_rounds":usize::from(data.get("recovery").is_some()),"regenerations":t.calls.saturating_sub(1)
    })
}
pub fn records(t: &Trace) -> Value {
    let mut counts = std::collections::BTreeMap::new();
    let steps=t.steps.iter().filter(|s|t.order.contains(&s.node.id)).map(|s|{
 let role=Role::owner(s.node.op);
 *counts.entry(format!("{role:?}")).or_insert(0usize)+=1;
 json!({"role":role,"operation":s.node.op,"node":s.node.id,"inputs":s.node.inputs,"artifact":s.node.id,"type":s.node.output,"status":s.status,"duration_ns":s.duration_ns})
 }).collect::<Vec<_>>();
    json!({"request":t.request_id,"graph":t.graph_id,"steps":steps,"counts":counts,"verification":t.verification,"coordination_ns":t.routing_ns+t.construction_ns+t.validation_ns,"calls":t.calls,"tokens":t.generated_tokens})
}
pub fn check(tool: &Prepared, v: &Value) -> Option<bool> {
    let close = |a: f64, b: f64| {
        a.is_finite()
            && b.is_finite()
            && (a - b).abs() <= 1e-10_f64.max(a.abs().max(b.abs()) * 1e-10)
    };
    Some(match tool {
        Prepared::Arithmetic(e) => return e.reference(v),
        Prepared::Statistics(data, m) => {
            let n = data.len() as f64;
            let sum = data.iter().rev().sum::<f64>();
            let mean = sum / n;
            let ss = data.iter().map(|x| (x - mean).powi(2)).sum::<f64>();
            let mut sorted = data.clone();
            sorted.sort_by(f64::total_cmp);
            let mid = sorted[(data.len() - 1) / 2].midpoint(sorted[data.len() / 2]);
            match m {
                Metric::Count => v.as_u64()? == data.len() as u64,
                Metric::Mean => close(v.as_f64()? * n, sum),
                Metric::Sum => close(v.as_f64()?, sum),
                Metric::Median => close(v.as_f64()?, mid),
                Metric::Maximum => v.as_f64()? == *sorted.last()?,
                Metric::Minimum => v.as_f64()? == sorted[0],
                Metric::PopulationVariance => close(v.as_f64()?, ss / n),
                Metric::SampleVariance => close(v.as_f64()?, ss / (n - 1.)),
                Metric::PopulationStdDev => close(v.as_f64()?, (ss / n).sqrt()),
                Metric::SampleStdDev => close(v.as_f64()?, (ss / (n - 1.)).sqrt()),
                Metric::MeanAndStdDev => {
                    close(v["mean"].as_f64()? * n, sum)
                        && close(v["population_std_dev"].as_f64()?, (ss / n).sqrt())
                }
                Metric::All => return None,
            }
        }
        Prepared::Fields(t, _) => match t {
            Tool::Extract { fields, field } => fields.0.get(field) == Some(v),
            Tool::Lookup { entries, key } => entries.0.get(key) == Some(v),
            Tool::Construct { fields } => {
                v.as_object()?.len() == fields.0.len()
                    && fields.0.iter().all(|(k, x)| v.get(k) == Some(x))
            }
            Tool::Select {
                fields,
                fields_to_keep,
            } => {
                v.as_object()?.len() == fields_to_keep.len()
                    && fields_to_keep
                        .iter()
                        .all(|k| v.get(k).is_some() && v.get(k) == fields.0.get(k))
            }
            Tool::Table {
                rows,
                key_field,
                key,
                value_field,
            } => {
                let mut found = rows.iter().filter(|r| r.0.get(key_field) == Some(key));
                found.next()?.0.get(value_field) == Some(v) && found.next().is_none()
            }
            _ => return None,
        },
    })
}

use crate::{Decision, Generation, Policy, Retrieval, verification as v};
use aether_core::Config;
use aether_retrieval as ir;
use anyhow::{Result, ensure};

#[derive(Default)]
pub(crate) struct Audit {
    pub generation: Value,
    pub retry: Option<String>,
    original: Option<v::Report>,
}
impl Audit {
    pub fn record(&mut self, prompt: &str, g: &Generation, c: &Config) {
        self.generation = json!({"model":c.inference.model,"state":g.state,"tokens":g.tokens,"prompt_hash":ir::hash(prompt),"wall_ns":g.diagnostics["wall_ns"],"stop_reason":g.diagnostics["stop_reason"]})
    }
    pub fn evaluate(
        &mut self,
        q: &str,
        data: &Value,
        d: &Decision,
        ev: &[ir::Evidence],
        project: bool,
    ) -> Result<Value> {
        if let Some(tool) = &d.prepared {
            let value = if d.policy == Policy::Hybrid {
                &data["result"]
            } else {
                data
            };
            let valid = check(tool, value);
            return Ok(
                json!({"original":data,"computed":value,"verified":valid,"contract":d.contract,"language_verified":false,"generation":self.generation,"disposition":match valid{Some(true)=>"Accept",Some(false)=>"Reject",None=>"ReturnPartial"}}),
            );
        }
        if d.policy != Policy::Grounded {
            return Ok(
                json!({"original":data,"generation":self.generation,"disposition":"ReturnPartial","outcome":"Unverifiable"}),
            );
        }
        let mut out = data.clone();
        let retry = self.original.is_some();
        if retry && data.get("retry").is_none() {
            return Ok(out);
        }
        let raw = if retry {
            data["retry"]["raw"].as_str()
        } else {
            data["generation"]["answer"].as_str()
        };
        let mut c = v::grounded(q, raw.unwrap_or(""), ev, project);
        if retry
            && self
                .original
                .as_ref()
                .is_some_and(|old| old.raw.trim() == c.answer.trim())
        {
            out["retry"]["repeated"] = json!(true);
            return Ok(out);
        }
        if raw.is_none() {
            c.state = v::Completion::Failed
        }
        let report = v::verify(&c)?;
        if !retry {
            out["candidate"] = self.generation.clone();
            self.original = Some(report.clone());
        }
        out["verification"] = json!(report);
        Ok(out)
    }
    pub fn expand(
        &mut self,
        q: &str,
        r: &Retrieval<'_>,
        hits: &[ir::Hit],
        ev: &mut Vec<ir::Evidence>,
        c: &Config,
        data: &Value,
    ) -> Result<Value> {
        let mut out = data.clone();
        let old = self.original.as_ref().expect("validated audit dependency");
        if old.state != v::Completion::Complete
            || old.factual == v::Finding::ConflictingEvidence
            || r.memory.is_some()
        {
            return Ok(out);
        }
        // Keep the original labels and prompt contract. A new source cannot retroactively validate an unknown label.
        let mut order = ev.iter().map(|e| e.hit.clone()).collect::<Vec<_>>();
        let mut extra = 0;
        for h in hits.iter().take(r.limits.candidates) {
            let ch = &r.index.chunks[h.index];
            if !order.iter().any(|a| a.index == h.index)
                && ch.text.len() <= r.limits.evidence_bytes.min(65536)
                && v::applicable(q, &ch.text)
            {
                order.push(h.clone());
                extra += 1;
            }
        }
        if old.accepted.is_some() && extra == 0 {
            return Ok(out);
        }
        let mut limits = r.limits.clone();
        limits.top_k = (ev.len() + 1).min(limits.candidates).min(32);
        let mut expanded = r.index.select(&order, &limits)?;
        r.index.verify(&expanded)?;
        let template = r.context.as_ref().map(|v| v.template).unwrap_or_default();
        let render = |es: &[ir::Evidence]| ir::context::render(q, es, &[], template);
        let allowed = ir::context::Budget {
            capacity: c.inference.context_length as usize,
            reserve: c.inference.max_output_tokens as usize,
            max_bytes: c.graph.max_input_bytes,
        }
        .allowance()?;
        let changed = expanded.len() > ev.len()
            && expanded.starts_with(ev)
            && render(&expanded).len() <= allowed;
        if !changed {
            expanded = ev.clone()
        }
        let next = v::grounded(q, &old.raw, &expanded, false);
        let inspected = v::verify(&next)?;
        let mut recovered = None;
        if inspected.factual == v::Finding::ConflictingEvidence {
            out["verification"] = json!(inspected);
        } else if old.accepted.is_none() {
            if old.claim.is_some() && old.outcome != v::Finding::InvalidFormat {
                recovered = v::recover_value(&next);
            }
            if let Some(answer) = &recovered {
                out["verification"] = json!(answer)
            } else if changed
                && !inspected.bindings.is_empty()
                && inspected.factual != v::Finding::Contradicted
            {
                let prompt = render(&expanded);
                ensure!(prompt.len() <= allowed, "retry prompt budget");
                self.retry = Some(prompt);
            }
        }
        out["recovery"] = json!({"trigger":old.outcome,"original":old,"expanded":changed,"new_hash":inspected.evidence_hash,"eligible_excluded":extra,"extracted":recovered.is_some(),"additional_bytes":render(&expanded).len().saturating_sub(render(ev).len()),"source":if changed{expanded.last()}else{None}});
        *ev = expanded;
        Ok(out)
    }
}
