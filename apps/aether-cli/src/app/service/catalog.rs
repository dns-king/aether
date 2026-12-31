use super::*;
pub fn valid(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 80
        && s.bytes()
            .all(|x| x.is_ascii_alphanumeric() || b"_-".contains(&x))
}
fn safe(p: &Path) -> bool {
    let Ok(m) = p.symlink_metadata() else {
        return false;
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 1024 != 0 {
            return false;
        }
    }
    !m.is_symlink()
}
pub(super) fn checked(root: &Path, name: &str) -> Result<PathBuf> {
    let p = root.join(name);
    ensure!(
        safe(root)
            && safe(&p)
            && p.canonicalize()?.parent() == Some(root.canonicalize()?.as_path())
    );
    Ok(p)
}
fn names(root: &Path) -> impl Iterator<Item = String> {
    fs::read_dir(root)
        .into_iter()
        .flatten()
        .take(1024)
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
}
impl App {
    pub fn indexes(&self) -> Vec<String> {
        let mut v = vec!["example".into()];
        for n in names(&self.local.dir) {
            if let Some(s) = n.strip_suffix(".sqlite")
                && valid(s)
                && s != "example"
                && checked(&self.local.dir, &n).is_ok()
            {
                v.push(s.into())
            }
        }
        v
    }
    pub fn runs(&self) -> Vec<String> {
        let mut v = vec!["example".into()];
        for n in names(&self.c.benchmark.output_directory) {
            if valid(&n) && n.starts_with("suite-") {
                v.push(n)
            }
        }
        v
    }
    pub fn run_dir(&self, id: &str) -> Result<PathBuf> {
        ensure!(valid(id) && id.starts_with("suite-"));
        let p = checked(&self.c.benchmark.output_directory, id)?;
        let mut size = 0;
        for (i, e) in fs::read_dir(&p)?.enumerate() {
            let f = e?.path();
            ensure!(i < 128 && safe(&f));
            size += f.metadata()?.len();
            ensure!(size <= 128 * 1024 * 1024);
        }
        Ok(p)
    }
    pub fn summary(&self, id: &str) -> Result<Reply> {
        if id == "example" {
            return Ok(Reply::done(serde_json::from_str(include_str!(
                "../../web/example.json"
            ))?));
        }
        let p = self.run_dir(id)?;
        let audit = suite::audit(&p)?;
        let read =
            |f: &str| -> Result<Value> { Ok(serde_json::from_slice(&fs::read(p.join(f))?)?) };
        let m = read("manifest.json")?;
        let plan = read("plan.json")?;
        let s = read("summary.json")?;
        ensure!(m["id"] == id);
        let mut report = json!({"id":id,"audit":audit,"status":m["status"],"revision":m["git"],"profile":plan["profile"],"datasets":{},"results":{}});
        for j in plan["jobs"].as_array().context("jobs")? {
            let k = j["name"].as_str().context("job")?;
            report["datasets"][k] = j["dataset"].clone();
            let r = &s["results"][k];
            let mut block = json!({"peak_bytes":r["peak_bytes"],"frontier":r["frontier"],"conditions":{},"skipped":r.get("skip").is_some(),"model_digest":m["experiments"][k]["metadata"]["native"]["model"]["digest"]});
            if let Some(arms) = r["conditions"].as_object() {
                for (arm, stats) in arms {
                    let mut out = json!({});
                    for (field, v) in stats.as_object().context("fields")? {
                        if !matches!(field.as_str(), "family" | "budgets") {
                            out[field] = v.clone()
                        }
                    }
                    // Ratios of matched means use the same token/time population.
                    if let (Some(tokens), Some(ns)) = (
                        stats["tokens"]["mean"].as_f64(),
                        stats["generation_ns"]["mean"].as_f64(),
                    ) && ns > 0.0
                        && stats["tokens"]["n"] == stats["generation_ns"]["n"]
                    {
                        out["decode_rate"] = json!({"mean":tokens*1e9/ns,"n":stats["tokens"]["n"]});
                    }
                    if let (Some(mean), Some(n)) = (
                        stats["calls"]["mean"].as_f64(),
                        stats["calls"]["n"].as_u64(),
                    ) {
                        out["scored_calls"] = json!(
                            (mean
                                * n as f64
                                * if k == "prefix" {
                                    j["repetitions"].as_f64().context("prefix repetitions")?
                                } else {
                                    1.0
                                })
                            .round() as u64
                        );
                    }
                    block["conditions"][arm] = out;
                }
            }
            report["results"][k] = block;
        }
        Ok(Reply::done(report))
    }
}
