#![forbid(unsafe_code)]
mod resources;
use aether_inference::Timings;
pub use resources::*;
use serde::Serialize;

pub fn seconds(ns: u64) -> f64 {
    ns as f64 / 1e9
}
pub fn rate(count: Option<u64>, ns: Option<u64>) -> Option<f64> {
    let duration = seconds(ns?);
    let tokens = count?;
    (duration > 0.0).then(|| tokens as f64 / duration)
}
#[derive(Serialize, Debug)]
pub struct Metrics {
    pub client_seconds: f64,
    pub backend_seconds: Option<f64>,
    pub load_seconds: Option<f64>,
    pub prompt_tokens_per_second: Option<f64>,
    pub generation_tokens_per_second: Option<f64>,
    pub end_to_end_generated_tokens_per_second: Option<f64>,
    pub total_tokens: Option<u64>,
    pub client_backend_delta_seconds: Option<f64>,
}
impl Metrics {
    pub fn new(t: &Timings, wall: u64) -> Self {
        let client_seconds = seconds(wall);
        let backend_seconds = t.total_duration_ns.map(seconds);
        Self {
            client_seconds,
            backend_seconds,
            load_seconds: t.load_duration_ns.map(seconds),
            prompt_tokens_per_second: rate(t.prompt_eval_count, t.prompt_eval_duration_ns),
            generation_tokens_per_second: rate(t.eval_count, t.eval_duration_ns),
            end_to_end_generated_tokens_per_second: rate(t.eval_count, Some(wall)),
            total_tokens: t
                .prompt_eval_count
                .zip(t.eval_count)
                .and_then(|(a, b)| a.checked_add(b)),
            client_backend_delta_seconds: backend_seconds.map(|b| client_seconds - b),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rates() {
        let m = Metrics::new(
            &Timings {
                prompt_eval_count: Some(2),
                prompt_eval_duration_ns: Some(500_000_000),
                eval_count: Some(6),
                eval_duration_ns: Some(2_000_000_000),
                total_duration_ns: Some(3_000_000_000),
                ..Default::default()
            },
            4_000_000_000,
        );
        assert_eq!(m.prompt_tokens_per_second, Some(4.));
        assert_eq!(m.generation_tokens_per_second, Some(3.));
        assert_eq!(m.total_tokens, Some(8));
        assert_eq!(m.client_backend_delta_seconds, Some(1.));
        assert_eq!(m.end_to_end_generated_tokens_per_second, Some(1.5));
    }
    #[test]
    fn undefined() {
        assert_eq!(rate(Some(4), Some(0)), None);
        assert_eq!(Metrics::new(&Timings::default(), 0).total_tokens, None);
    }
}
