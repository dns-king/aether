use super::*;
use data::Row;
fn shuffle(rows: &mut [&Row], mut seed: u64) {
    for i in (1..rows.len()).rev() {
        rows.swap(i, random(&mut seed) as usize % (i + 1))
    }
}
fn stream(
    rows: &[&Row],
    kind: &str,
    alpha: f64,
    seed: u64,
    a: &Artifact,
    fixed: usize,
) -> Result<Value> {
    let mut bandit = Bandit::new(N + 1, 1., alpha, seed)?;
    let mut rng = seed;
    let mut cum = 0.;
    let mut regret = 0.;
    let mut explore = 0;
    let mut freq = [0; 7];
    let mut curve = vec![];
    let mut family = BTreeMap::<&str, (usize, f64, f64)>::new();
    let t = Instant::now();
    for (k, r) in rows.iter().enumerate() {
        let (i, y) = if kind == "linucb" || kind == "greedy" {
            let x = a.ridge.scale.transform(&r.x, N)?;
            let (action, y, bonus) =
                bandit.step(&x, r.eligible, |pick| r.y(pick as usize, DEFAULT))?;
            explore += usize::from(bonus);
            (action as usize, y)
        } else {
            let i = match kind {
                "random" => r
                    .choices()
                    .nth(random(&mut rng) as usize % r.choices().count())
                    .unwrap(),
                "fixed" if r.eligible[fixed] => fixed,
                "ridge" => a
                    .ridge
                    .decide(&r.x, r.eligible, Some(a.margin))?
                    .selected
                    .unwrap() as usize,
                _ => 6,
            };
            (i, r.y(i, DEFAULT))
        };
        let loss = r.y(r.oracle(), DEFAULT) - y;
        ensure!(loss >= -1e-10, "negative regret");
        freq[i] += 1;
        cum += y;
        regret += loss;
        let g = family.entry(&r.sample.family).or_default();
        g.0 += 1;
        g.1 += y;
        g.2 += loss;
        if (k + 1) % 20 == 0 || k + 1 == rows.len() {
            curve.push(json!({"step":k+1,"cumulative":cum,"regret":regret,"actions":freq}))
        }
    }
    let n = rows.len() as f64;
    Ok(
        json!({"policy":kind,"alpha":alpha,"seed":seed,"n":rows.len(),"reward":cum,"mean":cum/n,"regret":regret,"mean_regret":regret/n,"exploration":explore as f64/n,"frequency":freq,"curve":curve,"families":family,"ns":t.elapsed().as_nanos()}),
    )
}
pub fn run(
    train: &[Row],
    val: &[Row],
    test: &[Row],
    shift: &[Row],
    a: &Artifact,
    log: &mut File,
) -> Result<Value> {
    let fixed = evaluate::best(train, DEFAULT);
    let mut dev = vec![];
    let mut best = (0., -1.);
    for alpha in [0., 0.1, 0.5, 1.] {
        let mut mean = 0.;
        for seed in 1..=3 {
            let mut rows = val.iter().collect::<Vec<_>>();
            shuffle(&mut rows, seed);
            let r = stream(&rows, "linucb", alpha, seed, a, fixed)?;
            mean += r["mean"].as_f64().unwrap() / 3.;
            line(log, &json!({"order":"development","result":r}))?
        }
        if mean > best.1 {
            best = (alpha, mean)
        }
        dev.push(json!({"alpha":alpha,"mean":mean}));
    }
    let mut summary = json!({"development":dev,"alpha":best.0,"lambda":1.});
    for order in ["random", "grouped", "changing", "shift", "limited"] {
        for kind in ["random", "fixed", "adaptive", "ridge", "greedy", "linucb"] {
            let mut values = vec![];
            for seed in 101..=110 {
                let mut rows = test.iter().collect::<Vec<_>>();
                shuffle(&mut rows, seed);
                match order {
                    "grouped" => rows.sort_by_key(|r| &r.sample.family),
                    "changing" => rows.sort_by_key(|r| r.sample.required.len()),
                    "shift" => {
                        let mut extra = shift.iter().collect::<Vec<_>>();
                        shuffle(&mut extra, seed + 700);
                        rows.extend(extra)
                    }
                    "limited" => rows.truncate(40),
                    _ => (),
                }
                let r = stream(
                    &rows,
                    kind,
                    if kind == "linucb" { best.0 } else { 0. },
                    seed,
                    a,
                    fixed,
                )?;
                line(log, &json!({"order":order,"result":r}))?;
                values.push(r);
            }
            for field in [
                "mean",
                "reward",
                "regret",
                "mean_regret",
                "exploration",
                "ns",
            ] {
                summary[order][kind][field] = json!(evaluate::avg(
                    values.iter().filter_map(|v| v[field].as_f64())
                ))
            }
        }
    }
    Ok(summary)
}
