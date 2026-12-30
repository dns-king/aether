use crate::{router::*, tools::*};
use aether_core::Config;
use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    Acquire,
    CheckGrounded,
    Audit,
    Expand,
    Regenerate,
    Input,
    SelectCorpus,
    Retrieve(usize),
    FuseRanks,
    RetrieveMemory,
    SelectEvidence,
    GenerateGrounded,
    ValidateCitations,
    EvidenceResult,
    Compute(Intent),
    Validate(Contract),
    Infer,
    Explain,
    Assemble,
    Collect,
}
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Type {
    Report,
    Request,
    Corpus,
    Candidates,
    Ranked,
    VerifiedMemory,
    EvidenceSet,
    CitationReport,
    Value,
    Verified,
    Text,
    Object,
}
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Node {
    pub id: u32,
    pub op: Op,
    pub inputs: Vec<u32>,
    pub output: Type,
}
#[derive(Clone, Debug, Serialize)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub output: u32,
}
#[derive(Debug, Serialize)]
pub struct Schedule {
    pub order: Vec<u32>,
    pub depth: usize,
    pub edges: usize,
    pub operations: usize,
    pub calls: u32,
    #[serde(skip)]
    pub(crate) index: HashMap<u32, usize>,
    #[serde(skip)]
    pub(crate) uses: Vec<usize>,
}
impl Graph {
    pub fn build(d: &Decision) -> Result<Self> {
        ensure!(d.accepted(), "{}", d.reason);
        let mut nodes = vec![];
        let mut node = |op, inputs, output| {
            let id = nodes.len() as u32;
            nodes.push(Node {
                id,
                op,
                inputs,
                output,
            });
            id
        };
        let source = node(Op::Input, vec![], Type::Request);
        let output = if d.verification.is_some() && d.policy == Policy::Grounded {
            let ranked = node(Op::Acquire, vec![source], Type::Ranked);
            let mut inputs = vec![ranked];
            if d.memory {
                let corpus = node(Op::SelectCorpus, vec![source], Type::Corpus);
                inputs.push(node(Op::RetrieveMemory, vec![corpus], Type::VerifiedMemory))
            }
            let evidence = node(Op::SelectEvidence, inputs, Type::EvidenceSet);
            let generated = node(Op::GenerateGrounded, vec![evidence], Type::Text);
            node(Op::CheckGrounded, vec![evidence, generated], Type::Report)
        } else if let Some(mode) = d.retrieval {
            let corpus = node(Op::SelectCorpus, vec![source], Type::Corpus);
            let list = mode
                .components()
                .iter()
                .map(|&i| node(Op::Retrieve(i), vec![corpus], Type::Candidates))
                .collect();
            let merged = node(Op::FuseRanks, list, Type::Ranked);
            let mut context = vec![merged];
            if d.memory {
                context.push(node(Op::RetrieveMemory, vec![corpus], Type::VerifiedMemory));
            }
            let evidence = node(Op::SelectEvidence, context, Type::EvidenceSet);
            let mut inputs = vec![evidence];
            if d.policy == Policy::Grounded {
                let generated = node(Op::GenerateGrounded, vec![evidence], Type::Text);
                inputs.push(node(
                    Op::ValidateCitations,
                    vec![evidence, generated],
                    Type::CitationReport,
                ));
            }
            node(Op::EvidenceResult, inputs, Type::Object)
        } else if d.policy == Policy::Direct {
            let text = node(Op::Infer, vec![source], Type::Text);
            node(
                Op::Validate(Contract::PlainText),
                vec![text],
                Type::Verified,
            )
        } else {
            let value = node(
                Op::Compute(*d.required_tools.first().context("missing tool")?),
                vec![source],
                Type::Value,
            );
            let verified = node(Op::Validate(d.contract), vec![value], Type::Verified);
            if d.policy == Policy::Hybrid {
                let explanation = node(Op::Explain, vec![verified], Type::Text);
                node(Op::Assemble, vec![verified, explanation], Type::Object)
            } else {
                verified
            }
        };
        let output = if let Some(v) = d.verification {
            ensure!(!v.regenerate || v.expand, "regeneration needs expansion");
            ensure!(
                !v.expand || d.policy == Policy::Grounded,
                "recovery requires grounded input"
            );
            ensure!(!v.expand || !d.memory, "scoped prompt cannot be expanded");
            let checked = if d.policy == Policy::Grounded {
                output
            } else {
                node(Op::Audit, vec![output], Type::Report)
            };
            if v.expand {
                let more = node(Op::Expand, vec![checked], Type::Report);
                if v.regenerate {
                    let retry = node(Op::Regenerate, vec![more], Type::Object);
                    node(Op::Audit, vec![retry], Type::Report)
                } else {
                    more
                }
            } else {
                checked
            }
        } else {
            output
        };
        Ok(Self { nodes, output })
    }
    pub fn validate(&self, c: &Config, d: &Decision) -> Result<Schedule> {
        let g = &c.graph;
        let retry = d.verification.is_some_and(|v| v.regenerate);
        if d.verification.is_some() {
            let template = Self::build(d)?;
            ensure!(
                self.output == template.output && self.nodes == template.nodes,
                "unapproved agent graph"
            )
        }
        let n = self.nodes.len();
        ensure!(n > 0 && n <= g.max_nodes, "node budget or empty graph");
        let mut index = HashMap::new();
        for (i, node) in self.nodes.iter().enumerate() {
            ensure!(index.insert(node.id, i).is_none(), "duplicate node")
        }
        let target = *index.get(&self.output).context("missing graph output")?;
        let mut children = vec![vec![]; n];
        let mut counts = vec![0; n];
        let mut queue = VecDeque::new();
        let (mut edges, mut operations, mut calls) = (0usize, 0usize, 0u32);
        for (i, node) in self.nodes.iter().enumerate() {
            edges = edges
                .checked_add(node.inputs.len())
                .context("edge overflow")?;
            ensure!(edges <= g.max_edges, "edge budget exceeded");
            let mut types = vec![];
            let mut seen = HashSet::new();
            for id in &node.inputs {
                let j = *index.get(id).context("missing dependency")?;
                ensure!(i != j && seen.insert(j), "self or duplicate dependency");
                types.push(self.nodes[j].output);
                children[j].push(i);
            }
            counts[i] = types.len();
            if types.is_empty() {
                queue.push_back(i);
            }
            use Type::*;
            let expected = match (node.op, types.as_slice()) {
                (Op::Acquire, [Request]) if d.verification.is_some() && d.retrieval.is_some() => {
                    Ranked
                }
                (Op::CheckGrounded, [EvidenceSet, Text]) if d.verification.is_some() => {
                    operations += 1;
                    Report
                }
                (Op::Audit, [Object | Verified]) if d.verification.is_some() => {
                    operations += d.prepared.as_ref().map_or(1, Prepared::cost);
                    Report
                }
                (Op::Expand, [Report]) if d.verification.is_some_and(|v| v.expand) => {
                    operations += 1;
                    Report
                }
                (Op::Regenerate, [Report]) if retry => {
                    calls += 1;
                    Object
                }
                (Op::Input, []) => Request,
                (Op::SelectCorpus, [Request]) if d.retrieval.is_some() => Corpus,
                (Op::Retrieve(i), [Corpus])
                    if d.retrieval.is_some_and(|m| m.components().contains(&i)) =>
                {
                    Candidates
                }
                (Op::FuseRanks, [Candidates, ..])
                    if types.iter().all(|t| *t == Candidates)
                        && d.retrieval.is_some_and(|m| {
                            node.inputs
                                .iter()
                                .map(|id| self.nodes[index[id]].op)
                                .eq(m.components().iter().map(|&i| Op::Retrieve(i)))
                        }) =>
                {
                    Ranked
                }
                (Op::RetrieveMemory, [Corpus]) if d.memory => VerifiedMemory,
                (Op::SelectEvidence, [Ranked, VerifiedMemory]) if d.memory => EvidenceSet,
                (Op::SelectEvidence, [Ranked]) if !d.memory => EvidenceSet,
                (Op::GenerateGrounded, [EvidenceSet]) if d.policy == Policy::Grounded => {
                    calls += 1;
                    Text
                }
                (Op::ValidateCitations, [EvidenceSet, Text]) => CitationReport,
                (Op::EvidenceResult, [EvidenceSet]) if d.policy == Policy::Search => Object,
                (Op::EvidenceResult, [EvidenceSet, CitationReport])
                    if d.policy == Policy::Grounded =>
                {
                    Object
                }
                (Op::Compute(kind), [Request]) if d.required_tools.contains(&kind) => {
                    operations = operations
                        .checked_add(d.prepared.as_ref().context("missing operation")?.cost())
                        .context("operation overflow")?;
                    Value
                }
                (Op::Validate(k), [Value | Text]) if k == d.contract => Verified,
                (Op::Infer, [Request]) if d.policy == Policy::Direct => {
                    calls += 1;
                    Text
                }
                (Op::Explain, [Verified]) if d.policy == Policy::Hybrid => {
                    calls += 1;
                    Text
                }
                (Op::Assemble, [Verified, Text]) => Object,
                (Op::Collect, [Verified | Object, ..])
                    if types.iter().all(|t| matches!(t, Verified | Object)) =>
                {
                    Object
                }
                _ => bail!("invalid operation or incompatible references"),
            };
            ensure!(node.output == expected, "wrong output type");
        }
        ensure!(operations <= g.max_operations, "operation budget exceeded");
        ensure!(
            calls == d.expected_calls + u32::from(retry)
                && calls <= 1 + u32::from(retry)
                && calls <= c.execution.max_calls.unwrap_or(1 + u32::from(retry))
                && (!d.deterministic_only || calls == 0),
            "inference budget exceeded"
        );
        if calls > 0 {
            ensure!(
                c.execution.session_tokens.is_none_or(
                    |n| n >= u64::from(c.inference.max_output_tokens) * u64::from(calls)
                ),
                "token budget exceeded"
            );
        }
        let uses = children.iter().map(Vec::len).collect();
        let mut depth = vec![1; n];
        let mut order = vec![];
        while let Some(i) = queue.pop_front() {
            order.push(self.nodes[i].id);
            for &j in &children[i] {
                depth[j] = depth[j].max(depth[i] + 1);
                counts[j] -= 1;
                if counts[j] == 0 {
                    queue.push_back(j);
                }
            }
        }
        ensure!(order.len() == n, "dependency cycle");
        // In an acyclic graph with exactly one sink every node reaches that sink.
        ensure!(
            children
                .iter()
                .enumerate()
                .all(|(i, v)| v.is_empty() == (i == target)),
            "unreachable or unused output"
        );
        ensure!(
            matches!(
                self.nodes[target].output,
                Type::Verified | Type::Object | Type::Request | Type::Report
            ),
            "unvalidated output"
        );
        ensure!(depth[target] <= g.max_depth, "depth budget exceeded");
        Ok(Schedule {
            order,
            depth: depth[target],
            edges,
            operations,
            calls,
            index,
            uses,
        })
    }
}
