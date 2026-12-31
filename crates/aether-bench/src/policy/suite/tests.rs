use super::*;
fn cfg() -> Config {
    Config::load(None, |_| None, &[], false).unwrap().0
}
fn empty(profile: &str) -> Spec<'_> {
    Spec {
        profile,
        only: None,
        artifact: None,
        dataset: None,
        weights: None,
        embedding: "minilm",
        ollama: false,
    }
}
#[test]
fn dry_planning_without_models() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let mut c = cfg();
    c.benchmark.output_directory = tmp.path().join("never");
    for profile in ["smoke", "offline", "controlled", "full"] {
        let p = run(&c, empty(profile), true, &Cancellation::default())?;
        if matches!(profile, "smoke" | "offline") {
            assert_eq!(p["max_calls"], 0)
        } else {
            assert!(
                p["jobs"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|j| j["max_calls"] != 0)
                    .all(|j| j["skip"].is_string())
            )
        }
        assert!(!c.benchmark.output_directory.exists())
    }
    Ok(())
}
#[test]
fn reproducible_inputs() -> Result<()> {
    let (docs, q) = fixtures::fresh(false)?;
    assert_eq!((docs.len(), q.len()), (120, 120));
    assert_eq!(
        fingerprint(&(&docs, &q)),
        fingerprint(&fixtures::fresh(false)?)
    );
    let mut c = cfg();
    c.execution.memory_policy = aether_core::Policy::Reject;
    assert!(
        Admission::assess(
            &c,
            aether_inference::Snapshot {
                available_bytes: Some(0),
                working_set_bytes: Some(0),
                attribution: "complete"
            }
        )
        .denied
    );
    Ok(())
}
#[test]
fn audit_round_trip() -> Result<()> {
    let d = tempfile::tempdir()?;
    let path = d.path();
    let j = design(&cfg(), &empty("smoke"))?.remove(0);

    let name = j.name.clone();
    let k = &j.conditions[0];
    let id = fingerprint(&(&name, &j.dataset, &j.queries[0], k));
    let r = json!({"experiment":name,"query":j.queries[0],"index":0,"condition":k,"id":id,"order":0,"group":"a","family":"a","metrics":{"quality":true,"ns":1}});
    assert!(journal::check(&j, &[&r, &r]).is_err());
    assert!(journal::check(&j, &[]).is_err());
    let mut bad = r.clone();
    bad["query"] = json!("alternate");
    assert!(journal::check(&j, &[&bad]).is_err());
    let plan = json!({"jobs":[j],"id":"test","schema":1});
    write_json(&path.join("plan.json"), &plan)?;
    let mut m = json!({"id":"test","plan":fingerprint(&plan),"status":"running","experiments":{},"traces":{}});
    write_json(&path.join("manifest.json"), &m)?;
    assert!(audit(path).is_err());
    let raw = path.join("records.jsonl");
    let mut f = File::create_new(&raw)?;
    for (i, q) in j.queries.iter().enumerate() {
        let mut v = r.clone();
        v["index"] = json!(i);
        v["order"] = json!(i);
        v["query"] = json!(q);
        v["id"] = json!(fingerprint(&(&name, &j.dataset, q, k)));
        line(&mut f, &v)?
    }
    m["status"] = json!("complete");
    m["journal"] = json!(ir::hash(fs::read(raw)?));
    m["experiments"][&name] = json!({"status":"complete"});
    write_json(&path.join("manifest.json"), &m)?;
    journal::finish(path)?;
    audit(path)?;
    write_json(&path.join("summary.json"), &json!({}))?;
    assert!(audit(path).is_err());
    Ok(())
}
#[test]
fn exact_matches_exhaustive_rendering() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("corpus");
    fs::create_dir(&root)?;
    for (file, body) in [
        ("a.txt", "Ledger \"red\" \\ first"),
        ("b.txt", "Ledger blue\nsecond"),
        ("c.txt", "Ledger distractor"),
    ] {
        fs::write(root.join(file), body)?
    }
    let db = temp.path().join("index.sqlite");
    ir::Build {
        root: &root,
        path: &db,
        corpus: "tiny",
        settings: Default::default(),
        provider: None,
        dry: false,
        rebuild: false,
    }
    .run(|| Ok(()))?;
    let idx = ir::Index::open(&db, None)?;
    let mut l = data::limits();
    let mut q = data::Sample {
        group: "tiny".into(),
        family: "pair".into(),
        query: "Ledger?".into(),
        answer: vec![],
        target: Target::Conflict,
        budget: 1500,
        required: vec!["a.txt".into(), "b.txt".into()],
    };
    let hits = idx.rank(
        ir::Mode::Lexical,
        &q.query,
        None,
        &l,
        &mut Default::default(),
    )?;
    assert_eq!(hits.len(), 3);
    let result = evidence::probe(&idx, &hits, &q, &l)?.unwrap();
    let boundary = result.min_prompt.unwrap();
    assert_eq!(result.stage(false, false), "selector");
    assert_eq!(result.stage(true, false), "policy");
    assert_eq!(
        evidence::probe(&idx, &hits[..1], &q, &l)?
            .unwrap()
            .stage(false, false),
        "retrieval"
    );
    for limit in [1, 2, 5] {
        l.top_k = limit;
        for raw in [3, 8192] {
            l.evidence_bytes = raw;
            for budget in [boundary - 1, boundary, boundary + 1] {
                q.budget = budget;
                let expected = (0..8).any(|mask| {
                    let filter = hits
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| mask & (1 << i) != 0)
                        .map(|(_, h)| h.clone())
                        .collect::<Vec<_>>();
                    let ev = idx.select(&filter, &l).unwrap();
                    q.required
                        .iter()
                        .all(|p| ev.iter().any(|e| &e.chunk.path == p))
                        && ir::prompt(&q.query, &ev).len() <= budget
                });
                assert_eq!(
                    expected,
                    evidence::probe(&idx, &hits, &q, &l)?
                        .unwrap()
                        .witness
                        .is_some()
                );
            }
        }
    }
    q.target = Target::Unsupported;
    q.required.clear();
    assert!(evidence::probe(&idx, &hits, &q, &l)?.is_none());
    Ok(())
}

#[test]
fn offline_without_artifacts_keeps_context_controls() -> Result<()> {
    let jobs = design(&cfg(), &empty("offline"))?;
    let fresh = jobs.iter().find(|j| j.name == "fresh").unwrap();
    assert!(fresh.skip.is_none() && fresh.conditions.contains(&"Mmr".to_string()));
    assert!(!fresh.conditions.contains(&"Learned".to_string()));
    let historical = jobs.iter().find(|j| j.name == "test").unwrap();
    assert!(historical.skip.is_some());
    Ok(())
}
