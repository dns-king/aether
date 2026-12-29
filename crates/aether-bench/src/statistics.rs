use aether_inference::Response;
use aether_telemetry::{Metrics, Resources};
use serde::Serialize;
use serde_json::{Value, json};

#[derive(Serialize, Debug)]
pub(crate) struct Stats {
    n: usize,
    min: f64,
    max: f64,
    mean: f64,
    median: f64,
    sample_sd: Option<f64>,
    p90: f64,
    p95: f64,
    unstable_tail: bool,
}
pub(crate) fn describe(mut x: Vec<f64>) -> Option<Stats> {
    if x.is_empty() {
        return None;
    }
    x.sort_by(f64::total_cmp);
    let n = x.len();
    let mean = x.iter().sum::<f64>() / n as f64;
    let quantile = |p: f64| {
        let position = p * (n - 1) as f64;
        let a = x[position.floor() as usize];
        a + (x[position.ceil() as usize] - a) * position.fract()
    };
    Some(Stats {
        n,
        min: x[0],
        max: x[n - 1],
        mean,
        median: quantile(0.5),
        sample_sd: (n > 1)
            .then(|| (x.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (n - 1) as f64).sqrt()),
        p90: quantile(0.9),
        p95: quantile(0.95),
        unstable_tail: n < 100,
    })
}

#[derive(Default)]
pub struct Counts {
    pub attempted: usize,
    pub successful: usize,
    validated: usize,
    correct: usize,
}
impl Counts {
    pub fn add(&mut self, success: bool, correct: Option<bool>) {
        self.attempted += 1;
        if success {
            self.successful += 1;
            if let Some(pass) = correct {
                self.validated += 1;
                self.correct += usize::from(pass);
            }
        }
    }
    pub fn summary(&self) -> Value {
        let ratio = |a: usize, b: usize| (b > 0).then(|| a as f64 / b as f64);
        json!({
            "attempted": self.attempted,
            "successful": self.successful,
            "failed": self.attempted-self.successful,
            "infrastructure_success_rate": ratio(self.successful,self.attempted),
            "validated": self.validated,
            "correct": self.correct,
            "deterministic_correctness_rate": ratio(self.correct,self.validated)
        })
    }
}

#[derive(Default)]
pub struct Group {
    counts: Counts,
    client: Vec<f64>,
    backend: Vec<f64>,
    load: Vec<f64>,
    prompt_rate: Vec<f64>,
    generation_rate: Vec<f64>,
    tokens: Vec<f64>,
    memory: Vec<f64>,
    aggregate_tokens: u128,
    aggregate_ns: u128,
}
impl Group {
    pub fn add(
        &mut self,
        success: Option<(&Response, &Metrics)>,
        resources: &Resources,
        correct: Option<bool>,
    ) {
        self.counts.add(success.is_some(), correct);
        let Some((r, m)) = success else { return };
        self.client.push(m.client_seconds);
        self.backend.extend(m.backend_seconds);
        self.load.extend(m.load_seconds);
        self.prompt_rate.extend(m.prompt_tokens_per_second);
        self.generation_rate.extend(m.generation_tokens_per_second);
        self.tokens.extend(r.timings.eval_count.map(|n| n as f64));
        if resources.sampling_error.is_none() {
            self.memory.extend(
                resources
                    .sampled_peak_aether_working_set_bytes
                    .map(|n| n as f64),
            );
        }
        if let (Some(n), Some(ns)) = (r.timings.eval_count, r.timings.eval_duration_ns)
            && ns > 0
        {
            self.aggregate_tokens += n as u128;
            self.aggregate_ns += ns as u128;
        }
    }
    pub fn summary(self) -> Value {
        let aggregate = (self.aggregate_ns > 0)
            .then(|| self.aggregate_tokens as f64 * 1e9 / self.aggregate_ns as f64);
        json!({
            "counts": self.counts.summary(),
            "client_seconds": describe(self.client),
            "backend_seconds": describe(self.backend),
            "load_seconds": describe(self.load),
            "prompt_tokens_per_second": describe(self.prompt_rate),
            "generation_tokens_per_second": describe(self.generation_rate),
            "generated_tokens": describe(self.tokens),
            "sampled_peak_aether_working_set_bytes": describe(self.memory),
            "aggregate_generation_tokens_per_second": aggregate
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn small_samples() {
        assert!(describe(vec![]).is_none());
        let s = describe(vec![1.]).unwrap();
        assert_eq!(s.sample_sd, None);
        assert!(s.unstable_tail);
        assert_eq!(s.p95, 1.);
    }
    #[test]
    fn distribution() {
        let s = describe(vec![3., 1., 2.]).unwrap();
        assert_eq!(s.median, 2.);
        assert_eq!(s.sample_sd, Some(1.));
        assert_eq!(s.p90, 2.8);
        assert_eq!(s.p95, 2.9);
        assert_eq!(describe(vec![2., 4.]).unwrap().median, 3.);
    }
}
