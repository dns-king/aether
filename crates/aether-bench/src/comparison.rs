use crate::{Record, statistics::describe, workload::Step};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Default)]
pub(crate) struct Comparison {
    groups: BTreeMap<String, Distribution>,
    pairs: BTreeMap<(usize, String), Vec<Point>>,
}
#[derive(Default)]
struct Distribution {
    states: BTreeMap<String, usize>,
    values: BTreeMap<&'static str, Vec<f64>>,
    tokens: u128,
    ns: u128,
}
struct Point {
    seq: usize,
    condition: String,
    resident: bool,
    wall: f64,
    hash: [u8; 32],
    tokens: Option<u64>,
}
impl Comparison {
    pub fn add(&mut self, seq: usize, s: &Step, id: &str, r: &Record) {
        let key = format!(
            "{}/{}",
            if s.warmup { "warmup" } else { "measured" },
            s.condition
        );
        let d = self.groups.entry(key).or_default();
        let e = &r.execution;
        *d.states
            .entry(json!(e.state).as_str().unwrap().into())
            .or_default() += 1;
        d.values
            .entry("admission_ns")
            .or_default()
            .push(e.admission.overhead_ns as f64);
        if r.error.is_some() {
            return;
        }
        let Some((resp, m)) = r.response.as_ref().zip(r.metrics.as_ref()) else {
            return;
        };
        let t = &e.latency;
        for (name, value) in [
            ("first_visible_ns", t.first_visible_ns),
            ("first_data_ns", t.first_data_ns),
            ("first_record_ns", t.first_record_ns),
            ("terminal_ns", t.terminal_ns),
            ("content_events", t.content_events),
            ("max_event_gap_ns", t.max_event_gap_ns),
            ("delivery_ns", t.delivery_ns),
            ("processing_ns", t.processing_ns),
            ("prompt_eval_count", resp.timings.prompt_eval_count),
            ("eval_count", resp.timings.eval_count),
        ] {
            d.values
                .entry(name)
                .or_default()
                .extend(value.map(|x| x as f64));
        }
        for (name, value) in [
            ("client_seconds", Some(m.client_seconds)),
            ("backend_seconds", m.backend_seconds),
            ("load_seconds", m.load_seconds),
            ("prompt_tokens_per_second", m.prompt_tokens_per_second),
            (
                "generation_tokens_per_second",
                m.generation_tokens_per_second,
            ),
        ] {
            d.values.entry(name).or_default().extend(value);
        }
        if r.resources.sampling_error.is_none() {
            d.values
                .entry("mean_system_cpu_percent")
                .or_default()
                .extend(r.resources.mean_system_cpu_percent);
            for (name, value) in [
                (
                    "minimum_available_bytes",
                    r.resources.minimum_available_bytes,
                ),
                (
                    "combined_peak_bytes",
                    r.resources.sampled_peak_aether_plus_candidates_bytes,
                ),
            ] {
                d.values
                    .entry(name)
                    .or_default()
                    .extend(value.map(|x| x as f64));
            }
        }
        if let (Some(n), Some(ns)) = (resp.timings.eval_count, resp.timings.eval_duration_ns)
            && ns > 0
        {
            d.tokens += u128::from(n);
            d.ns += u128::from(ns);
        }
        if !s.warmup {
            self.pairs
                .entry((s.round, id.into()))
                .or_default()
                .push(Point {
                    seq,
                    condition: s.condition.clone(),
                    resident: r.before.state == "resident" && r.after.state == "resident",
                    wall: m.client_seconds,
                    hash: Sha256::digest(&resp.text).into(),
                    tokens: resp.timings.eval_count,
                });
        }
    }
    pub fn summary(self) -> Value {
        let groups:BTreeMap<_,_>=self.groups.into_iter().map(|(key,d)|{
            let stats:BTreeMap<_,_>=d.values.into_iter().map(|(k,v)|(k,describe(v))).collect();
            (key,json!({"states":d.states,"stats":stats,"aggregate_generation_tokens_per_second":(d.ns>0).then(||d.tokens as f64*1e9/d.ns as f64)}))
        }).collect();
        let mut pairs = vec![];
        let mut deltas: BTreeMap<String, Vec<f64>> = BTreeMap::new();
        for ((round, id), mut points) in self.pairs {
            points.sort_by(|a, b| a.condition.cmp(&b.condition));
            for (i, a) in points.iter().enumerate() {
                for b in &points[i + 1..] {
                    if a.condition == b.condition || !a.resident || !b.resident {
                        continue;
                    }
                    let delta = b.wall - a.wall;
                    let same = a.hash == b.hash;
                    if same {
                        let key = format!("{} minus {}", b.condition, a.condition);
                        deltas
                            .entry(format!(
                                "{key}, {} first",
                                if a.seq < b.seq {
                                    &a.condition
                                } else {
                                    &b.condition
                                }
                            ))
                            .or_default()
                            .push(delta);
                        deltas.entry(key).or_default().push(delta);
                    }
                    pairs.push(json!({"round":round,"workload":id,"a":a.condition,"b":b.condition,"sequence":[a.seq,b.seq],"same_text":same,"tokens":[a.tokens,b.tokens],"b_minus_a_seconds":delta}));
                }
            }
        }
        let stats: BTreeMap<_, _> = deltas.into_iter().map(|(k, v)| (k, describe(v))).collect();
        json!({"conditions":groups,"resident_pairs":pairs,"same_text_deltas_seconds":stats})
    }
}
