use super::*;
pub fn median(mut x: Vec<u64>) -> u64 {
    x.sort_unstable();
    x[x.len() / 2]
}
pub fn distribution(mut xs: Vec<f64>) -> Value {
    if xs.is_empty() {
        return Value::Null;
    }
    xs.sort_by(f64::total_cmp);
    let n = xs.len();
    let q = |f: f64| {
        let a = (n - 1) as f64 * f;
        xs[a.floor() as usize] + (xs[a.ceil() as usize] - xs[a.floor() as usize]) * a.fract()
    };
    let mut result = json!(describe(xs.clone()));
    result["iqr"] = json!(q(0.75) - q(0.25));
    result["p50"] = result["median"].clone();
    if n < 20 {
        result["p95"] = Value::Null;
        result["p90"] = Value::Null
    }
    result
}
pub fn paired(values: &[(String, f64, f64)]) -> Value {
    if values.is_empty() {
        return Value::Null;
    }
    let mut groups = BTreeMap::new();
    let (mut wins, mut losses, mut base, mut change) = (0, 0, 0., 0.);
    for (k, a, b) in values {
        let delta = b - a;
        wins += usize::from(delta > 0.);
        losses += usize::from(delta < 0.);
        base += a;
        change += delta;
        let g = groups.entry(k).or_insert((0., 0));
        g.0 += delta;
        g.1 += 1;
    }
    let groups = groups.into_values().collect::<Vec<_>>();
    let interval = if groups.len() > 1 {
        let mut rng = 827;
        let mut draws = Vec::with_capacity(10000);
        for _ in 0..10000 {
            let (mut d, mut n) = (0., 0);
            for _ in &groups {
                let g = groups[random(&mut rng) as usize % groups.len()];
                d += g.0;
                n += g.1
            }
            draws.push(d / n as f64)
        }
        draws.sort_by(f64::total_cmp);
        json!([draws[250], draws[9749]])
    } else {
        Value::Null
    };
    json!({"n":values.len(),"clusters":groups.len(),"delta":change/values.len()as f64,"relative":(base!=0.).then(||change/base),"higher":wins,"equal":values.len()-wins-losses,"lower":losses,"ci95":interval})
}
fn dominates(a: [f64; 3], b: [f64; 3]) -> bool {
    a != b && a[0] >= b[0] && a[1] <= b[1] && a[2] <= b[2]
}
fn metrics(rows: &[&Value]) -> Value {
    let mut all = BTreeMap::<String, Vec<f64>>::new();
    for r in rows {
        for (k, v) in r["metrics"].as_object().unwrap() {
            if let Some(x) = number(v) {
                all.entry(k.clone()).or_default().push(x)
            }
        }
    }
    let mut v = json!({"questions":rows.len()});
    for (k, xs) in all {
        v[k] = distribution(xs)
    }
    if let Some(n) = v["ns"]["mean"].as_f64().filter(|n| *n > 0.) {
        v["queries_per_second"] = json!(1e9 / n)
    }
    v
}
pub fn number(x: &Value) -> Option<f64> {
    x.as_f64().or_else(|| x.as_bool().map(f64::from))
}
fn breakdown(rows: &[&Value], key: &str) -> Value {
    let mut groups = BTreeMap::<String, Vec<&Value>>::new();
    for &r in rows {
        if let Some(s) = r[key].as_str() {
            groups.entry(s.to_owned()).or_default().push(r)
        }
    }
    let mut v = json!({});
    for (k, rs) in groups {
        v[k] = metrics(&rs)
    }
    v
}
pub fn summarize(j: &Job, rows: &[&Value]) -> Result<Value> {
    let map = rows
        .iter()
        .map(|&r| {
            (
                (
                    r["index"].as_u64().unwrap(),
                    r["condition"].as_str().unwrap(),
                ),
                r,
            )
        })
        .collect::<BTreeMap<_, _>>();
    let mut results = json!({});
    let mut points = BTreeMap::new();
    let base = if j.conditions.iter().any(|k| k == "Mmr") {
        "Mmr"
    } else {
        &j.conditions[0]
    };
    for k in &j.conditions {
        let set = rows
            .iter()
            .copied()
            .filter(|r| r["condition"] == *k)
            .collect::<Vec<_>>();
        let mut v = metrics(&set);
        v["family"] = breakdown(&set, "family");
        let mut counts = BTreeMap::<String, usize>::new();
        let mut budgets = BTreeMap::<usize, Vec<&Value>>::new();
        for &r in &set {
            let d = &r["detail"];
            for key in ["stage", "fallback", "reason", "final_stage"] {
                if let Some(s) = d[key].as_str() {
                    *counts.entry(format!("{key}/{s}")).or_default() += 1
                }
            }
            if let Some(b) = d["budget"].as_u64() {
                budgets.entry(b as usize).or_default().push(r)
            }
        }
        for (b, rs) in budgets {
            v["budgets"][b.to_string()] = metrics(&rs)
        }
        v["counts"] = json!(counts);
        for field in ["quality", "complete", "ns", "bytes", "tokens"] {
            let matched = set
                .iter()
                .filter_map(|r| {
                    let a = map.get(&(r["index"].as_u64()?, base))?;
                    Some((
                        r["group"].as_str()?.to_string(),
                        number(&a["metrics"][field])?,
                        number(&r["metrics"][field])?,
                    ))
                })
                .collect::<Vec<_>>();
            if k != base {
                v["paired"][field] = paired(&matched)
            }
        }
        if !matches!(
            k.as_str(),
            "Oracle" | "Proposed" | "gold" | "BestFixed" | "Rule" | "Random"
        ) && set.len() == j.queries.len()
            && let (Some(q), Some(b), Some(n)) = (
                v["complete"]["mean"].as_f64(),
                v["bytes"]["mean"].as_f64(),
                v["ns"]["mean"].as_f64(),
            )
        {
            points.insert(k, [q, b, n]);
        }
        results[k] = v
    }
    let frontier = points
        .iter()
        .filter(|(_, p)| !points.values().any(|q| dominates(*q, **p)))
        .map(|(k, _)| k)
        .collect::<Vec<_>>();
    Ok(
        json!({"baseline":base,"conditions":results,"frontier":frontier,"points":points,"objectives":["complete_max","bytes_min","ns_min"]}),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paired_cluster() {
        let mut v = vec![("x".to_owned(), 0., 1.); 4];
        v.push(("y".into(), 0., 0.));
        let a = paired(&v);
        assert_eq!(a, paired(&v));
        assert_eq!(a["clusters"], 2);
        assert_eq!(a["delta"], 0.8);
        assert!(a["relative"].is_null());
        assert!(distribution(vec![0.; 4])["p95"].is_null());
        assert!(paired(&[]).is_null());
    }
    #[test]
    fn pareto() {
        let a = [1., 3., 2.];
        assert!(!dominates(a, a));
        assert!(dominates(a, [1., 3., 3.]));
        assert!(!dominates(a, [0., 2., 2.]));
    }
}
