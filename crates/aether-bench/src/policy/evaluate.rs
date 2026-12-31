use super::*;
use data::Row;
pub fn avg(values: impl Iterator<Item = f64>) -> Option<f64> {
    let (sum, n) = values.fold((0., 0), |(s, n), v| (s + v, n + 1));
    (n > 0).then(|| sum / n as f64)
}
pub fn best(rows: &[Row], w: Reward) -> usize {
    (0..7)
        .max_by(|&a, &b| {
            let value = |i: usize| {
                avg(rows
                    .iter()
                    .map(|r| r.y(if r.eligible[i] { i } else { 6 }, w)))
                .unwrap()
            };
            value(a).total_cmp(&value(b)).then(b.cmp(&a))
        })
        .unwrap()
}
fn observations(rows: &[Row], w: Reward) -> Vec<Observation> {
    rows.iter()
        .map(|r| Observation {
            x: r.x,
            rewards: std::array::from_fn(|i| r.cells[i].as_ref().map(|c| c.outcome.reward(w))),
        })
        .collect()
}
fn utility(model: &Ridge, rows: &[Row], threshold: Option<f64>, w: Reward) -> Result<(f64, usize)> {
    let mut total = 0.;
    let mut fallback = 0;
    for r in rows {
        let d = model.decide(&r.x, r.eligible, threshold)?;
        fallback += usize::from(d.fallback.is_some());
        total += r.y(d.selected.context("no action")? as usize, w)
    }
    Ok((total / rows.len() as f64, fallback))
}
pub fn train(dir: &Path, path: &Path) -> Result<Value> {
    let train = data::load(dir, "train")?;
    let val = data::load(dir, "validation")?;
    let mut grid = vec![];
    let mut winner = None;
    for w in [
        DEFAULT,
        Reward([0.4, 0.2, 0.1, 0.3]),
        Reward([0.7, 0.2, 0.05, 0.05]),
    ] {
        let observations = observations(&train, w);
        for lambda in [0.01, 0.1, 1., 10.] {
            let model = Ridge::fit(&observations, N, lambda)?;
            for margin in [0., 0.01, 0.03] {
                let (score, count) = utility(&model, &val, Some(margin), w)?;
                grid.push(json!({"weights":w,"lambda":lambda,"margin":margin,"validation":score,"fallbacks":count,"fixed":best(&train,w)}));
                if w == DEFAULT && winner.as_ref().is_none_or(|(v, _, _)| score > *v) {
                    winner = Some((score, model.clone(), margin))
                }
            }
        }
    }
    let (_, ridge, margin) = winner.unwrap();
    let a = Artifact::new(
        ridge,
        ir::policy::identity(),
        data::digest(&train)?,
        data::digest(&val)?,
        git(&["rev-parse", "HEAD"]).unwrap_or_else(|| "unknown".into()),
        margin,
    );
    a.save(path)?;
    Ok(
        json!({"grid":grid,"lambda":a.ridge.lambda,"margin":a.margin,"artifact":fingerprint(&a),"bytes":fs::metadata(path)?.len()}),
    )
}
pub fn name(i: usize) -> String {
    if i == 7 {
        "Legacy".into()
    } else {
        format!("{:?}", ACTIONS[i])
    }
}
pub(super) fn pick(r: &Row, policy: &str, fixed: usize, seed: &mut u64) -> usize {
    let i = match policy {
        "BestFixed" => fixed,
        "Oracle" => r.oracle(),
        "Random" => r
            .choices()
            .nth(random(seed) as usize % r.choices().count())
            .unwrap(),
        "Rule" => {
            if r.x[5] > 0. || r.x[6] > 0. || r.x[7] > 0. {
                2
            } else if r.x[11] > 0.2 {
                0
            } else {
                1
            }
        }
        _ => (0..8).find(|&i| name(i) == policy).unwrap(),
    };
    if i == 7 || r.eligible[i] { i } else { 6 }
}
pub(super) fn paired(rows: &[Row], base: &[usize], choices: &[usize]) -> Value {
    let mut groups = BTreeMap::<&str, (f64, usize)>::new();
    let mut diffs = vec![];
    let mut oracle = 0.;
    let mut bytes = [0usize; 2];
    let mut coverage = vec![];
    for ((r, &a), &b) in rows.iter().zip(base).zip(choices) {
        let delta = r.y(b, DEFAULT) - r.y(a, DEFAULT);
        diffs.push(delta);
        let g = groups.entry(&r.sample.group).or_default();
        g.0 += delta;
        g.1 += 1;
        oracle += r.y(r.oracle(), DEFAULT) - r.y(a, DEFAULT);
        let [x, y] = [a, b].map(|i| r.cells[i].as_ref().unwrap());
        bytes[0] += x.bytes;
        bytes[1] += y.bytes;
        if let Some((c, d)) = x.outcome.complete.zip(y.outcome.complete) {
            coverage.push(100. * (f64::from(d) - f64::from(c)))
        }
    }
    let groups = groups.into_values().collect::<Vec<_>>();
    let mut seed = 827;
    let mut means = Vec::new();
    if groups.len() > 1 {
        for _ in 0..1000 {
            let mut sum = 0.;
            let mut n = 0;
            for _ in &groups {
                let (s, k) = groups[random(&mut seed) as usize % groups.len()];
                sum += s;
                n += k
            }
            means.push(sum / n as f64)
        }
        means.sort_by(f64::total_cmp);
    }
    let sum = diffs.iter().sum::<f64>();
    json!({"delta":sum/rows.len()as f64,"gap_closed":(oracle>1e-9).then(||sum/oracle),"byte_reduction":(bytes[0]>0).then(||1.-bytes[1]as f64/bytes[0]as f64),"coverage_pp":avg(coverage.into_iter()),"clusters":groups.len(),"ci95":(!means.is_empty()).then(||[means[25],means[974]]),"seed":827,"paired":diffs})
}
fn metrics(rows: &[Row], choices: &[usize]) -> Value {
    let cells = rows
        .iter()
        .zip(choices)
        .map(|(r, &i)| r.cells[i].as_ref().unwrap())
        .collect::<Vec<_>>();
    let mut dist = BTreeMap::new();
    for &i in choices {
        *dist.entry(name(i)).or_insert(0) += 1
    }
    let mut families = BTreeMap::<&str, Vec<f64>>::new();
    for (r, c) in rows.iter().zip(&cells) {
        families
            .entry(&r.sample.family)
            .or_default()
            .push(c.outcome.reward(DEFAULT))
    }
    let family = families
        .into_iter()
        .map(|(k, x)| (k, describe(x)))
        .collect::<BTreeMap<_, _>>();
    json!({"actions":dist,"family":family,"utility":describe(cells.iter().map(|c|c.outcome.reward(DEFAULT)).collect()),
"complete":avg(cells.iter().filter_map(|c|c.outcome.complete.map(f64::from))),"recall":avg(cells.iter().filter_map(|c|c.outcome.recall)),"precision":avg(cells.iter().filter_map(|c|c.outcome.precision)),
"evidence":avg(cells.iter().map(|c|c.bytes as f64)),"prompt":avg(cells.iter().map(|c|c.prompt as f64)),"redundancy":avg(cells.iter().map(|c|c.redundancy)),
"unsupported_abstain":avg(cells.iter().filter(|c|c.outcome.target==Target::Unsupported).map(|c|f64::from(c.outcome.abstain))),
"selection_ns":describe(cells.iter().map(|c|c.ns as f64).collect()),
"regret":avg(rows.iter().zip(&cells).map(|(r,c)|r.y(r.oracle(),DEFAULT)-c.outcome.reward(DEFAULT)))})
}
pub fn evaluate(
    train: &[Row],
    rows: &[Row],
    model: Option<&Artifact>,
    log: &mut File,
) -> Result<Value> {
    let fixed = best(train, DEFAULT);
    let mut results = json!({});
    let mut selections = BTreeMap::new();
    let mut seed = 42;
    let mut signatures = BTreeMap::<String, usize>::new();
    let mut tied = 0;
    let mut gaps = vec![];
    for r in rows {
        let mut u = r.choices().map(|i| r.y(i, DEFAULT)).collect::<Vec<_>>();
        u.sort_by(|a, b| b.total_cmp(a));
        if u.len() > 1 {
            gaps.push(u[0] - u[1]);
            tied += usize::from(u[0] == u[1])
        }
        for i in r.choices().filter(|&i| r.y(i, DEFAULT) == u[0]) {
            *signatures.entry(name(i)).or_default() += 1
        }
    }
    for label in (0..8)
        .map(name)
        .chain(["BestFixed", "Random", "Rule", "Oracle"].map(String::from))
    {
        let choices = rows
            .iter()
            .map(|r| pick(r, &label, fixed, &mut seed))
            .collect::<Vec<_>>();
        results[&label] = metrics(rows, &choices);
        selections.insert(label, choices);
    }
    let mut differences = json!({});
    if let Some(a) = model {
        let mut preds = vec![];
        let mut errors = vec![];
        let mut fallback = BTreeMap::new();
        let mut times = vec![];
        let mut confident_errors = 0;
        for r in rows {
            let t = Instant::now();
            let d = a.ridge.decide(&r.x, r.eligible, Some(a.margin))?;
            times.push(t.elapsed().as_nanos() as f64);
            let i = d.selected.context("no action")? as usize;
            preds.push(i);
            if let Some(reason) = d.fallback {
                *fallback.entry(format!("{reason:?}")).or_insert(0) += 1
            } else if r.y(i, DEFAULT) + 1e-9 < r.y(r.oracle(), DEFAULT) {
                confident_errors += 1
            }
            for j in r.choices() {
                if let Some(s) = d.scores[j] {
                    errors.push((s - r.y(j, DEFAULT)).powi(2))
                }
            }
            line(
                log,
                &json!({"query":r.query_hash,"ranking":r.ranking,"family":r.sample.family,"decision":d,"reward":r.y(i,DEFAULT),"oracle":r.y(r.oracle(),DEFAULT)}),
            )?;
        }
        results["Learned"] = metrics(rows, &preds);
        let v = &mut results["Learned"];
        v["fallback"] = json!(fallback);
        v["nonfallback_suboptimal"] = json!(confident_errors);
        v["prediction_ns"] = json!(describe(times));
        v["rmse"] = json!(avg(errors.into_iter()).map(f64::sqrt));
        for k in ["Legacy", "Adaptive", "BestFixed", "Rule"] {
            differences[k] = paired(rows, &selections[k], &preds)
        }
    }
    Ok(
        json!({"n":rows.len(),"best_fixed":name(fixed),"co_wins":signatures,"ties":tied,"leading_gap":describe(gaps),"policies":results,"differences":differences}),
    )
}
pub fn ablate(train: &[Row], val: &[Row], test: &[Row], a: &Artifact) -> Result<Value> {
    let o = observations(train, DEFAULT);
    let mut result = json!({});
    for (key, width, threshold) in [
        ("query", 8, None),
        ("ranking", 14, None),
        ("cost", 18, None),
        ("full", N, None),
        ("fallback", N, Some(a.margin)),
    ] {
        let mut models = vec![];
        for lambda in [0.01, 0.1, 1., 10.] {
            let m = Ridge::fit(&o, width, lambda)?;
            models.push((utility(&m, val, threshold, DEFAULT)?.0, m))
        }
        let (_, m) = models
            .into_iter()
            .reduce(|a, b| if b.0 > a.0 { b } else { a })
            .unwrap();
        let mut choices = vec![];
        let mut times = vec![];
        for r in test {
            let t = Instant::now();
            let d = m.decide(&r.x, r.eligible, threshold)?;
            times.push(t.elapsed().as_nanos() as f64);
            choices.push(d.selected.unwrap() as usize)
        }
        result[key] = json!({"lambda":m.lambda,"bytes":serde_json::to_vec(&m)?.len(),"prediction_ns":describe(times),"shared_feature_ns":describe(test.iter().map(|r|r.feature_ns as f64).collect()),"result":metrics(test,&choices)});
    }
    Ok(result)
}
