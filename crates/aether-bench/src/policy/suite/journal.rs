use super::*;
fn read(dir: &Path, name: &str) -> Result<Value> {
    Ok(serde_json::from_slice(&fs::read(dir.join(name))?)?)
}
pub(super) fn check(j: &Job, rows: &[&Value]) -> Result<()> {
    let mut seen = BTreeSet::new();
    for r in rows {
        let i = r["index"].as_u64().context("index")? as usize;
        let k = r["condition"].as_str().context("condition")?;
        ensure!(
            j.queries.get(i).is_some_and(|v| r["query"] == *v)
                && j.conditions.iter().any(|v| v == k),
            "unplanned observation"
        );
        ensure!(
            r["id"] == fingerprint(&(&j.name, &j.dataset, &j.queries[i], k)) && seen.insert((i, k)),
            "invalid or duplicate observation"
        );
        ensure!(
            r["metrics"].get("quality").is_some()
                && r["group"].is_string()
                && r["family"].is_string(),
            "incomplete observation"
        );
    }
    ensure!(
        seen.len() == j.conditions.len() * j.queries.len(),
        "missing pairs in {}",
        j.name
    );
    Ok(())
}
fn reconstruct(dir: &Path) -> Result<Value> {
    let plan = read(dir, "plan.json")?;
    let m = read(dir, "manifest.json")?;
    ensure!(
        m["plan"] == fingerprint(&plan) && m["id"] == plan["id"] && plan["schema"] == 1,
        "plan identity mismatch"
    );
    for (name, expected) in m["traces"].as_object().context("interrupted manifest")? {
        ensure!(
            name.ends_with(".jsonl")
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || ".-".contains(c)),
            "unexpected trace path"
        );
        ensure!(
            ir::hash(fs::read(dir.join(name))?) == *expected,
            "changed trace"
        );
    }
    let raw = fs::read(dir.join("records.jsonl"))?;
    let rows = raw
        .lines()
        .map(|s| Ok(serde_json::from_str::<Value>(&s?)?))
        .collect::<Result<Vec<_>>>()?;
    let jobs: Vec<Job> = serde_json::from_value(plan["jobs"].clone())?;
    let reference = design(
        &Config::load(None, |_| None, &[], false)?.0,
        &Spec {
            profile: plan["profile"].as_str().unwrap_or("smoke"),
            only: None,
            artifact: None,
            dataset: None,
            weights: None,
            embedding: "minilm",
            ollama: false,
        },
    )?;
    for j in &jobs {
        ensure!(
            reference
                .iter()
                .any(|v| v.name == j.name && v.dataset == j.dataset && v.queries == j.queries),
            "dataset definition mismatch"
        );
    }
    let mut summary = json!({"id":m["id"],"status":m["status"],"manifest":fingerprint(&m),"observations":rows.len(),"results":{}});
    for (i, r) in rows.iter().enumerate() {
        ensure!(
            r["order"] == i && jobs.iter().any(|j| r["experiment"] == j.name),
            "invalid journal order or experiment"
        )
    }
    for j in jobs {
        let meta = &m["experiments"][&j.name];
        let set = rows
            .iter()
            .filter(|r| r["experiment"] == j.name)
            .collect::<Vec<_>>();
        if meta["status"] == "skipped" {
            ensure!(set.is_empty() && meta["reason"].is_string(), "invalid skip");
            summary["results"][&j.name] = json!({"skip":meta["reason"]});
            continue;
        }
        check(&j, &set)?;
        ensure!(
            meta["status"] == "complete",
            "incomplete experiment {}",
            j.name
        );
        let mut result = stats::summarize(&j, &set)?;
        result["peak_bytes"] = meta["resources"]["sampled_peak_aether_working_set_bytes"].clone();
        summary["results"][&j.name] = result;
    }
    ensure!(
        m["status"] == "complete" && m["journal"] == ir::hash(&raw),
        "interrupted or altered journal"
    );
    Ok(summary)
}
fn markdown(v: &Value) -> String {
    let mut text = String::from(
        "# Matched observations\n\n| Study | Condition | N | Mean primary | Complete | Mean bytes | Mean ns | Frontier |\n|---|---|---:|---:|---:|---:|---:|---|\n",
    );
    for (k, r) in v["results"].as_object().unwrap() {
        if let Some(arms) = r["conditions"].as_object() {
            for (name, stats) in arms {
                let show = |field: &str| {
                    stats[field]["mean"]
                        .as_f64()
                        .map(|x| format!("{x:.5}"))
                        .unwrap_or_else(|| "—".into())
                };
                let front = r["frontier"].as_array().unwrap().iter().any(|s| s == name);
                text += &format!(
                    "| {k} | {name} | {} | {} | {} | {} | {} | {} |\n",
                    stats["questions"],
                    show("quality"),
                    show("complete"),
                    show("bytes"),
                    show("ns"),
                    if front { "yes" } else { "—" }
                );
            }
        } else {
            text += &format!("| {k} | skipped | — | — | — | — | — | — |\n")
        }
    }
    text += "\nFrontier objectives maximize evidence coverage and minimize raw bytes and decision plus selection latency within each workload. See summary.json for paired intervals and sample denominators.\n";
    text
}
pub(super) fn finish(dir: &Path) -> Result<Value> {
    let v = match reconstruct(dir) {
        Ok(v) => v,
        Err(e) => {
            write_json(
                &dir.join("audit.json"),
                &json!({"valid":false,"reason":e.to_string()}),
            )?;
            return Err(e);
        }
    };
    write_json(&dir.join("summary.json"), &v)?;
    fs::write(dir.join("report.md"), markdown(&v))?;
    let check = audit(dir)?;
    write_json(&dir.join("audit.json"), &check)?;
    Ok(json!({"directory":dir,"audit":check}))
}
pub fn audit(dir: &Path) -> Result<Value> {
    let v = reconstruct(dir)?;
    ensure!(v == read(dir, "summary.json")?, "summary mismatch");
    ensure!(
        markdown(&v) == fs::read_to_string(dir.join("report.md"))?,
        "report mismatch"
    );
    Ok(json!({"valid":true,"records":v["observations"],"summary":fingerprint(&v)}))
}
pub fn report(dir: &Path) -> Result<String> {
    audit(dir)?;
    Ok(fs::read_to_string(dir.join("report.md"))?)
}
pub fn compare(a: &Path, b: &Path) -> Result<Value> {
    audit(a)?;
    audit(b)?;
    let p = read(a, "plan.json")?;
    let q = read(b, "plan.json")?;
    for k in [
        "jobs",
        "sampling",
        "selector",
        "reward",
        "embedding",
        "context",
        "model",
        "graph",
        "runtime",
        "admission",
    ] {
        ensure!(p[k] == q[k], "incompatible {k}")
    }
    let left = read(a, "manifest.json")?;
    let right = read(b, "manifest.json")?;
    for (name, job) in left["experiments"].as_object().context("experiments")? {
        let other = &right["experiments"][name];
        for field in ["policy", "native", "ollama"] {
            ensure!(
                job["metadata"][field] == other["metadata"][field],
                "incompatible {field} identity"
            )
        }
        ensure!(
            job["metadata"]["semantic"]["embedding"] == other["metadata"]["semantic"]["embedding"],
            "incompatible embedding identity"
        );
    }
    let records = |dir: &Path| -> Result<BTreeMap<String, Value>> {
        fs::read(dir.join("records.jsonl"))?
            .lines()
            .map(|l| {
                let r: Value = serde_json::from_str(&l?)?;
                Ok((r["id"].as_str().context("missing id")?.into(), r))
            })
            .collect()
    };
    let x = records(a)?;
    let y = records(b)?;
    ensure!(
        !x.is_empty() && x.keys().eq(y.keys()),
        "missing matched samples"
    );
    let mut groups = BTreeMap::<String, Vec<_>>::new();
    for (k, r) in x {
        let t = &y[&k];
        ensure!(r["group"] == t["group"], "scenario mismatch");
        for m in ["quality", "ns", "bytes", "complete", "tokens"] {
            if let Some((u, v)) =
                stats::number(&r["metrics"][m]).zip(stats::number(&t["metrics"][m]))
            {
                let key = format!(
                    "{}/{}/{}",
                    r["experiment"].as_str().unwrap(),
                    r["condition"].as_str().unwrap(),
                    m
                );
                groups.entry(key).or_default().push((
                    r["group"].as_str().unwrap().to_owned(),
                    u,
                    v,
                ));
            }
        }
    }
    Ok(json!(
        groups
            .into_iter()
            .map(|(k, v)| (k, stats::paired(&v)))
            .collect::<BTreeMap<_, _>>()
    ))
}
