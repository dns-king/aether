use super::*;
use exec::{Tool, arithmetic::Expression, tools::Summary};
use std::hint::black_box;
const BATCH: usize = 1000;
const ROUNDS: usize = 15;
pub(super) fn plan() -> Value {
    json!({"batch":BATCH,"rounds":ROUNDS,"warmup_batches":1,"model_calls":0,"unit":"ns per operation","sample":"fixed small synthetic inputs"})
}
pub(super) fn run(c: &Config, file: &mut File, cancel: &Cancellation) -> Result<Value> {
    let q = TaskRequest::text("Compute (81 - 12) / 3 + 7");
    let expr = Expression::parse("(81 - 12) / 3 + 7")?;
    let d = exec::route(q, c);
    let g = Graph::build(&d)?;
    g.validate(c, &d)?;
    let extract = serde_json::from_str::<Tool>(
        r#"{"op":"extract","fields":{"serial":"B-61","item":43},"field":"serial"}"#,
    )?
    .prepare()?
    .0;
    let lookup = serde_json::from_str::<Tool>(
        r#"{"op":"lookup","entries":{"x":"a","xx":"b","xy":"c"},"key":"xy"}"#,
    )?
    .prepare()?
    .0;
    let record = json!({"rate":7.2,"flag":true,"name":"Item"});
    let mut measurements = BTreeMap::new();
    let mut measure = |name: &str, op: &mut dyn FnMut()| -> Result<()> {
        let mut batches = vec![];
        for round in 0..=ROUNDS {
            ensure!(!cancel.requested(), "cancelled");
            let t = Instant::now();
            for _ in 0..BATCH {
                op();
            }
            let elapsed = t.elapsed().as_nanos() as u64;
            ensure!(elapsed > 0, "timer resolution insufficient");
            if round > 0 {
                batches.push(elapsed as f64 / BATCH as f64);
            }
            line(
                file,
                &json!({"operation":name,"batch_ns":elapsed,"iterations":BATCH,"round":round,"warmup":round==0}),
            )?;
        }
        measurements.insert(name.to_owned(), stats(batches));
        Ok(())
    };
    macro_rules! sample {
        ($name:literal,$op:expr) => {
            measure($name, &mut || {
                black_box($op);
            })?
        };
    }
    sample!(
        "parse",
        Expression::parse(black_box("(81 - 12) / 3 + 7")).unwrap()
    );
    sample!("arithmetic", black_box(&expr).evaluate().unwrap());
    sample!(
        "statistics",
        Summary::compute(black_box(&[2., 4., 4., 4., 5., 5., 7., 9.])).unwrap()
    );
    sample!("extract", black_box(&extract).execute().unwrap());
    sample!("lookup", black_box(&lookup).execute().unwrap());
    sample!(
        "serialization",
        serde_json::to_vec(black_box(&record)).unwrap()
    );
    sample!("routing", exec::route(black_box(q), c));
    sample!("graph_build", Graph::build(black_box(&d)).unwrap());
    sample!(
        "validation_and_sort",
        black_box(&g).validate(c, &d).unwrap()
    );
    let execute = || exec::run(black_box(q), c, cancel, &mut |_, _| unreachable!());
    ensure!(
        execute().status == Status::Completed,
        "overhead input exceeds configured limits"
    );
    sample!("routed", execute());
    let mut samples = vec![];
    for round in 0..ROUNDS {
        ensure!(!cancel.requested(), "cancelled");
        let mut ns = 0;
        for _ in 0..BATCH {
            let trace = black_box(execute()).trace;
            ns += trace.graph_ns - trace.validation_ns;
        }
        if ns > 0 {
            samples.push(ns as f64 / BATCH as f64);
        }
        line(
            file,
            &json!({"operation":"topological_execution","round":round,"warmup":false,"iterations":BATCH,"batch_ns":ns}),
        )?;
    }
    measurements.insert("topological_execution".to_owned(), stats(samples));
    Ok(json!({"ns_per_operation":measurements,"rounds":ROUNDS,"batch":BATCH}))
}
