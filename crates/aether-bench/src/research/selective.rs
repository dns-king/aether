use super::*;
use crate::workload::{BASELINE, Task};
use anyhow::bail;
use exec::{Generation, display};

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
enum Mode {
    Direct,
    Selective,
}
#[derive(Serialize, Clone, Copy)]
struct Entry {
    index: usize,
    round: usize,
    mode: Mode,
    warmup: bool,
}
fn workload(c: &Config) -> Result<(Vec<Task>, Vec<Entry>, usize)> {
    ensure!(
        !c.execution.stream,
        "matched comparison requires non-streaming inference"
    );
    ensure!(
        c.benchmark.measured_runs == 3 && c.benchmark.warmup_runs == 1,
        "comparison uses three rounds and one model warm-up"
    );
    let mut tasks: Vec<Task> = serde_json::from_str(BASELINE)?;
    let historical = tasks.len();
    tasks.extend(serde_json::from_str::<Vec<Task>>(MIXED)?);
    let mut ids = HashSet::new();
    ensure!(
        tasks.iter().all(|t| t.system.is_none()
            && ids.insert(&t.id)
            && !t.prompt.trim().is_empty()
            && t.max_tokens > 0),
        "invalid paired workload"
    );
    let mut steps = vec![Entry {
        index: 0,
        round: 0,
        mode: Mode::Direct,
        warmup: true,
    }];
    let start = c.inference.seed as usize % tasks.len();
    for round in 0..3 {
        for j in 0..tasks.len() {
            let index = (start + round + j) % tasks.len();
            let mut pair = [Mode::Direct, Mode::Selective];
            if !(index + round).is_multiple_of(2) {
                pair.reverse();
            }
            for mode in pair {
                steps.push(Entry {
                    index,
                    round,
                    mode,
                    warmup: false,
                });
            }
        }
    }
    Ok((tasks, steps, historical))
}
pub(super) fn plan(c: &Config) -> Result<Value> {
    let (tasks, steps, historical) = workload(c)?;
    let tokens: u64 = steps
        .iter()
        .map(|s| u64::from(tasks[s.index].max_tokens.min(c.inference.max_output_tokens)))
        .sum();
    Ok(
        json!({"model":c.inference.model,"workloads":tasks.len(),"historical":historical,"measured":steps.len()-1,"warmups":1,"configurations":2,"max_calls":steps.len(),"max_generation_budget":tokens,"tasks":tasks,"order":steps,"mode":"non_streaming"}),
    )
}

#[derive(Serialize, Clone, Debug)]
struct Observation {
    mode: Mode,
    category: String,
    split: &'static str,
    wall_ns: u64,
    routing_ns: Option<u64>,
    construction_ns: Option<u64>,
    tool_ns: Option<u64>,
    calls: u32,
    tokens: Option<u64>,
    correct: Option<bool>,
    completed: bool,
    truncated: bool,
    partial: bool,
    deterministic: bool,
}
#[derive(Default, Serialize)]
struct Totals {
    tasks: usize,
    completed: usize,
    truncated: usize,
    partial: usize,
    failures: usize,
    checked: usize,
    correct: usize,
    incorrect_deterministic: usize,
    calls: u64,
    tokens: Option<u64>,
    wall_ns: u128,
    routing_ns: u128,
    construction_ns: u128,
    tool_ns: u128,
}
fn totals<'a>(rows: impl Iterator<Item = &'a Observation>) -> Totals {
    let mut t = Totals {
        tokens: Some(0),
        ..Default::default()
    };
    for r in rows {
        t.tasks += 1;
        t.completed += usize::from(r.completed);
        t.partial += usize::from(r.partial);
        t.truncated += usize::from(r.truncated);
        t.failures += usize::from(!r.completed && !r.truncated);
        t.checked += usize::from(r.correct.is_some());
        t.correct += usize::from(r.correct == Some(true));
        t.incorrect_deterministic += usize::from(r.deterministic && r.correct == Some(false));
        t.calls += u64::from(r.calls);
        t.tokens = t.tokens.zip(r.tokens).and_then(|(a, b)| a.checked_add(b));
        t.wall_ns += u128::from(r.wall_ns);
        t.routing_ns += u128::from(r.routing_ns.unwrap_or(0));
        t.construction_ns += u128::from(r.construction_ns.unwrap_or(0));
        t.tool_ns += u128::from(r.tool_ns.unwrap_or(0));
    }
    t
}
fn comparison(d: Totals, s: Totals) -> Value {
    let valid = d.tasks == s.tasks && d.tasks > 0 && d.failures + s.failures == 0;
    let reduction = |a: f64, b: f64| ratio(b, a).filter(|_| valid).map(|x| 1. - x);
    let tokens = d
        .tokens
        .zip(s.tokens)
        .and_then(|(a, b)| reduction(a as f64, b as f64));
    let delta = ratio(d.correct as f64, d.checked as f64)
        .zip(ratio(s.correct as f64, s.checked as f64))
        .filter(|_| valid && s.checked == d.checked)
        .map(|(a, b)| (b - a) * 100.);
    json!({"direct":d,"selective":s,"avoided_calls":valid.then(||i128::from(d.calls)-i128::from(s.calls)),
 "call_reduction":reduction(d.calls as f64,s.calls as f64),"token_reduction":tokens,"latency_reduction":reduction(d.wall_ns as f64,s.wall_ns as f64),
 "speedup":ratio(d.wall_ns as f64,s.wall_ns as f64).filter(|_|valid),"correctness_delta_pp":delta})
}
fn summary(rows: &[Observation]) -> Value {
    let mut groups = BTreeMap::new();
    for row in rows {
        for name in [
            "overall".to_string(),
            format!("split/{}", row.split),
            format!("category/{}", row.category),
        ] {
            groups.entry(name).or_insert_with(Vec::new).push(row);
        }
    }
    let mut out = BTreeMap::new();
    for (key, g) in groups {
        let sum = |mode| totals(g.iter().copied().filter(|r| r.mode == mode));
        out.insert(key, comparison(sum(Mode::Direct), sum(Mode::Selective)));
    }
    json!(out)
}
fn pair(rows: &[Observation]) -> Value {
    let (d, s) = if rows[0].mode == Mode::Direct {
        (&rows[0], &rows[1])
    } else {
        (&rows[1], &rows[0])
    };
    json!({"first":rows[0].mode,"wall_delta_ns":i128::from(s.wall_ns)-i128::from(d.wall_ns),"strict":[d.correct,s.correct],"calls":[d.calls,s.calls],"tokens":[d.tokens,s.tokens],"comparison":summary(rows)["overall"]})
}
// A hybrid may retain computed evidence while losing its explanation to a length stop.
// Keep the partial status, and count the same transport event as in the direct arm.
fn length_stop(status: Status, generation: Option<State>) -> bool {
    status == Status::Truncated
        || (status == Status::Partial && generation == Some(State::Truncated))
}
pub(super) fn run(c: &Config, dir: &Path, file: &mut File, cancel: Cancellation) -> Result<Value> {
    let mut backend = RuntimeBackend::new(c)?;
    let meta = backend.discover_until(exec::deadline(c, Instant::now()), cancel.clone())?;
    ensure!(
        meta.model.digest.is_some(),
        "comparison requires an installed model digest"
    );
    write_json(&dir.join("backend.json"), &meta)?;
    let (tasks, steps, historical) = workload(c)?;
    let mut pairs = File::create_new(dir.join("pairs.jsonl"))?;
    let mut config = c.clone();
    let allowance = steps
        .iter()
        .map(|s| u64::from(tasks[s.index].max_tokens.min(c.inference.max_output_tokens)))
        .sum();
    config.execution.session_tokens.get_or_insert(allowance);
    let mut engine = InferenceEngine::new(&mut backend, &config, steps.len() as u64, allowance)?;
    crate::runner::journal(&mut engine, dir)?;
    let mut rows = vec![];
    let mut incomplete = false;
    for (seq, entry) in steps.iter().enumerate() {
        if cancel.requested() {
            incomplete = true;
            break;
        }
        let task = &tasks[entry.index];
        let mut current = c.clone();
        current.inference.max_output_tokens = task.max_tokens.min(c.inference.max_output_tokens);
        let split = if entry.index < historical {
            "baseline"
        } else {
            "held_out"
        };
        let mut inference: Option<Generation> = None;
        let mut trace = None;
        let start = Instant::now();
        let (answer, status) = match entry.mode {
            Mode::Direct => {
                match exec::generate(
                    &current,
                    &mut engine,
                    &task.prompt,
                    exec::deadline(&current, start),
                    cancel.clone(),
                ) {
                    Ok(g) => {
                        let status = match g.state {
                            State::Completed => Status::Completed,
                            State::Truncated => Status::Truncated,
                            _ => Status::Failed,
                        };
                        let text = g.text.clone();
                        inference = Some(g);
                        (text, status)
                    }
                    Err(e) => {
                        line(
                            file,
                            &json!({"sequence":seq,"entry":entry,"error":format!("{e:#}")}),
                        )?;
                        bail!("direct inference failed at {seq}")
                    }
                }
            }
            Mode::Selective => {
                let result = exec::run(
                    TaskRequest::text(&task.prompt),
                    &current,
                    &cancel,
                    &mut |prompt, end| {
                        let g = exec::generate(&current, &mut engine, prompt, end, cancel.clone())?;
                        let reply = Generation {
                            text: g.text.clone(),
                            state: g.state,
                            attempted: g.attempted,
                            tokens: g.tokens,
                            diagnostics: Value::Null,
                            resources: Default::default(),
                        };
                        inference = Some(g);
                        Ok(reply)
                    },
                );
                let answer = if result.status == Status::Truncated {
                    inference.as_ref().and_then(|g| g.text.clone())
                } else {
                    result.output.as_ref().map(display)
                };
                trace = Some(result.trace);
                (answer, result.status)
            }
        };
        let wall_ns = start.elapsed().as_nanos() as u64;
        let completed = status == Status::Completed;
        let truncated = length_stop(status, inference.as_ref().map(|g| g.state));
        let correct = answer
            .as_deref()
            .filter(|_| completed || truncated)
            .and_then(|s| task.validate(s));
        let t = trace.as_ref();
        let g = inference.as_ref();
        let obs = Observation {
            mode: entry.mode,
            category: task.category.clone(),
            split,
            wall_ns,
            routing_ns: t.map(|x| x.routing_ns),
            construction_ns: t.map(|x| x.construction_ns),
            tool_ns: t.map(|x| x.tool_ns),
            calls: u32::from(g.is_some_and(|x| x.attempted)),
            tokens: g.filter(|x| x.attempted).map_or(Some(0), |x| x.tokens),
            correct,
            completed,
            truncated,
            partial: status == Status::Partial,
            deterministic: t.is_some_and(|v| v.decision.policy == Policy::Deterministic),
        };
        line(
            file,
            &json!({"sequence":seq,"entry":entry,"workload":task.id,"limit":current.inference.max_output_tokens,"status":status,"observation":obs,"answer":answer,"trace":trace,"inference":g.map(|x|&x.diagnostics),"resources":g.map(|x|&x.resources)}),
        )?;
        if !entry.warmup {
            rows.push(obs);
            if rows.len().is_multiple_of(2) {
                line(
                    &mut pairs,
                    &json!({"workload":task.id,"round":entry.round,"pair":pair(&rows[rows.len()-2..])}),
                )?;
            }
        }
        if !completed && !truncated {
            incomplete = true;
            break;
        }
    }
    Ok(
        json!({"incomplete":incomplete,"measured":rows.len(),"budget_including_warmup":engine.usage(),"groups":summary(&rows)}),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hybrid_length_is_distinct_from_unavailable() {
        assert!(length_stop(Status::Partial, Some(State::Truncated)));
        assert!(!length_stop(Status::Partial, None));
        assert!(!length_stop(Status::Partial, Some(State::Failed)));
        assert!(!length_stop(Status::Rejected, Some(State::Rejected)));
    }
    #[test]
    fn reductions() {
        let result = comparison(Totals::default(), Totals::default());
        for k in [
            "token_reduction",
            "call_reduction",
            "speedup",
            "correctness_delta_pp",
            "latency_reduction",
        ] {
            assert!(result[k].is_null())
        }
        let t = |calls, tokens, wall_ns, correct| Totals {
            tasks: 4,
            calls,
            tokens,
            wall_ns,
            checked: 4,
            correct,
            ..Default::default()
        };
        let r = comparison(t(4, Some(80), 20, 2), t(1, Some(40), 5, 3));
        assert_eq!(r["avoided_calls"], 3);
        assert_eq!(r["token_reduction"], 0.5);
        assert_eq!(r["call_reduction"], 0.75);
        assert_eq!(r["speedup"], 4.);
        assert_eq!(r["latency_reduction"], 0.75);
        assert_eq!(r["correctness_delta_pp"], 25.);
        assert!(comparison(t(4, None, 20, 2), t(1, Some(2), 10, 2))["token_reduction"].is_null());
    }
    #[test]
    fn matched() {
        let c = Config::load(None, |_| None, &[], false).unwrap().0;
        let (tasks, steps, h) = workload(&c).unwrap();
        assert_eq!(h, 12);
        let original: Value = serde_json::from_str(BASELINE).unwrap();
        for i in 0..h {
            assert_eq!(tasks[i].prompt, original[i]["prompt"]);
        }
        for [a, b] in steps[1..].as_chunks::<2>().0 {
            assert_eq!(a.index, b.index);
            assert_ne!(a.mode, b.mode);
            assert_eq!(a.round, b.round);
        }
    }
}
