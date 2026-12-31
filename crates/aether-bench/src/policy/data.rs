use super::*;
use ir::{
    Hit, Index, Limits, Mode,
    context::{Budget, Options},
    policy::{apply, features, mask, room},
};
use std::collections::BTreeSet;
pub const SETS: [(&str, usize); 5] = [
    ("train", 48),
    ("validation", 12),
    ("test", 18),
    ("shift", 12),
    ("manual", 0),
];
#[derive(Serialize, Deserialize, Clone)]
pub struct Sample {
    pub family: String,
    pub group: String,
    pub query: String,
    pub required: Vec<String>,
    pub answer: Vec<String>,
    pub target: Target,
    pub budget: usize,
}
#[derive(Serialize, Deserialize, Clone)]
pub struct ResultCell {
    pub selected: Vec<String>,
    pub bytes: usize,
    pub prompt: usize,
    pub redundancy: f64,
    pub sufficiency: String,
    pub outcome: Outcome,
    pub ns: u128,
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Row {
    pub sample: Sample,
    pub query_hash: String,
    pub corpus: String,
    pub ranking: String,
    pub hits: Vec<Hit>,
    pub x: Features,
    pub eligible: Mask,
    pub cells: Vec<Option<ResultCell>>,
    pub feature_ns: u128,
}
impl Row {
    pub fn y(&self, i: usize, w: Reward) -> f64 {
        self.cells[i].as_ref().unwrap().outcome.reward(w)
    }
    pub fn choices(&self) -> impl Iterator<Item = usize> + '_ {
        (0..7).filter(|&i| self.eligible[i])
    }
    pub fn oracle(&self) -> usize {
        self.choices()
            .max_by(|&i, &j| {
                self.y(i, DEFAULT)
                    .total_cmp(&self.y(j, DEFAULT))
                    .then(j.cmp(&i))
            })
            .unwrap()
    }
}
pub fn limits() -> Limits {
    Limits::default()
}
pub fn budget(s: &Sample) -> Budget {
    Budget {
        capacity: 2048,
        reserve: 48,
        max_bytes: s.budget,
    }
}
pub fn db(dir: &Path, set: &str) -> PathBuf {
    dir.join(format!("{set}.sqlite"))
}
pub(super) fn source(n: usize) -> String {
    format!("{}.txt", &ir::hash(n.to_le_bytes())[..16])
}
pub(super) fn generate(split: usize, count: usize) -> Result<(Vec<String>, Vec<Sample>)> {
    let mut docs = vec![];
    let mut tasks = vec![];
    if count == 0 {
        let v: Value = serde_json::from_str(include_str!(
            "../../../../fixtures/policy/v1/technical.json"
        ))?;
        docs = serde_json::from_value(v["documents"].clone())?;
        for row in v["queries"].as_array().unwrap() {
            let keys: Vec<usize> = serde_json::from_value(row[1].clone())?;
            tasks.push(Sample {
                family: "technical".into(),
                group: "manual".into(),
                query: row[0].as_str().unwrap().into(),
                required: keys.into_iter().map(source).collect(),
                answer: vec![],
                target: match row[2].as_str() {
                    Some("facts") => Target::Facts,
                    Some("conflict") => Target::Conflict,
                    _ => Target::Unsupported,
                },
                budget: 1872,
            });
        }
        return Ok((docs, tasks));
    }
    let mut seed = 42 + split as u64;
    let subjects = [
        "Cedar", "Kestrel", "Dune", "Coral", "Mist", "Prairie", "Mica", "Cobalt", "Amber", "Larch",
        "Reed", "Quartz",
    ];
    let domains = [
        ["router", "mirror", "registry", "gateway"],
        ["station", "broker", "collector", "archive"],
        ["relay", "monitor", "spooler", "scheduler"],
        ["cluster", "probe", "terminal", "replica"],
    ];
    let fields = [
        ("port", "socket number", "timeout", "seconds"),
        ("channel", "radio frequency", "capacity", "units"),
        ("revision", "release number", "interval", "minutes"),
        ("zone", "allocation area", "quota", "items"),
    ];
    for i in 0..count {
        let kind = (random(&mut seed) % 4) as usize;
        let (field, syn, other, unit) = fields[kind];
        let subject = subjects[i % subjects.len()];
        let domain = domains[split][i % 4];
        let id = if split == 3 {
            format!("IO.{}_X-{:04}", subject, 8300 + i)
        } else {
            format!("{}-{:03}", subject, 100 + split * 200 + i)
        };
        let entity = format!("{id} {domain}");
        let a = (300 + random(&mut seed) % 600).to_string();
        let b = (10 + random(&mut seed) % 81).to_string();
        let z = (1000 + random(&mut seed) % 900).to_string();
        let offset = docs.len();
        let extra = [
            "Entries are signed by the local maintainer. ",
            "Review this value after a restart. ",
            "The production instance shares a rack with the standby. ",
            "Do not copy staging records. ",
        ][i % 4];
        let pad = |n: usize| {
            extra.repeat(if split == 3 {
                if i % 2 == 0 { 0 } else { 14 }
            } else {
                n % 6
            })
        };
        let brief = if i.is_multiple_of(3) {
            format!("{id} {field} = {a}")
        } else {
            format!("The {entity} uses {field} {a}.")
        };
        let marker = if i % 2 == 0 { "active" } else { "primary" };
        docs.extend([
            format!("{brief} {}", pad(i)),
            format!("{entity} {other} = {b} {unit}. {}", pad(i + 3)),
            format!("{entity} {marker} identifier = Q{a}. {}", pad(i + 1)),
            format!("{id} {domain} audit status = green. {}", pad(i + 2)),
            format!("{id} {domain} audit status = red."),
            format!("{id}B standby {domain} uses {field} {z}."),
            format!(
                "{entity} {field} and {other} inventory index. {}",
                pad(i + 4)
            ),
            format!("Handbook for {entity}. {syn} refers to the {field}."),
            format!("Maintenance reference for {entity}. See the {field} log."),
            format!("{entity} maintenance reference. See the {field} log, page {i}."),
        ]);
        let forms = [
            ["What is the", "List the", "Report the", "Locate the"],
            [
                "Find the configured",
                "Identify the",
                "Look up the",
                "Retrieve the",
            ],
            [
                "Which value is recorded for the",
                "Give the",
                "What is the documented",
                "Return the",
            ],
            [
                "After reading the applicable installation reports, state the",
                "For a migration review, identify the",
                "To finish the runbook, retrieve the",
                "In a concise response backed by citations, provide the",
            ],
        ];
        let ask = |k: usize| forms[split][(i + k) % 4];
        let pair = format!("{} {field} and {other} for {entity}?", ask(1));
        let cases = [
            (
                "lookup",
                format!("{} {field} of {entity}?", ask(0)),
                vec![0],
                vec![a.clone()],
            ),
            (
                "paraphrase",
                format!("{} {syn} assigned to {id}?", ask(2)),
                vec![0],
                vec![a.clone()],
            ),
            (
                "identifier",
                format!("{} {marker} identifier for {id}?", ask(3)),
                vec![2],
                vec![format!("Q{a}")],
            ),
            ("multiple", pair, vec![0, 1], vec![a.clone(), b.clone()]),
            (
                "conflict",
                format!("{} audit status of {entity}?", ask(2)),
                vec![3, 4],
                vec![],
            ),
            (
                "unsupported",
                format!("{} firmware author for {id}?", ask(1)),
                vec![],
                vec![],
            ),
            (
                "redundant",
                format!("{} {field} in the maintenance log of {id}?", ask(3)),
                vec![0],
                vec![a.clone()],
            ),
            (
                "ambiguous",
                format!("{} {field} for both {id} and {id}B?", ask(0)),
                vec![0, 5],
                vec![a.clone(), z],
            ),
            (
                "limited",
                format!("{} {other} in {unit} for {entity}?", ask(2)),
                vec![1],
                vec![b.clone()],
            ),
            (
                "structured",
                if split == 3 {
                    format!(
                        "Compare {id} to {id}B in a table with the primary {field}, standby {field} and primary {other}."
                    )
                } else {
                    format!(
                        "{} {field}, {other} and {marker} identifier of {id} as JSON.",
                        ask(1)
                    )
                },
                if split == 3 {
                    vec![0, 5, 1]
                } else {
                    vec![0, 1, 2]
                },
                vec![],
            ),
        ];
        for (family, query, targets, answer) in cases {
            let budget = if family == "limited" {
                520
            } else if split == 3 {
                [480, 700, 1300, 2600][i % 4]
            } else {
                [660, 1024, 1500, 1872][(random(&mut seed) % 4) as usize]
            };
            tasks.push(Sample {
                family: family.into(),
                group: id.clone(),
                query,
                required: targets.into_iter().map(|k| source(offset + k)).collect(),
                answer,
                target: match family {
                    "conflict" => Target::Conflict,
                    "unsupported" => Target::Unsupported,
                    _ => Target::Facts,
                },
                budget,
            })
        }
    }
    Ok((docs, tasks))
}
pub fn redundant(ev: &[ir::Evidence]) -> f64 {
    let sets = ev
        .iter()
        .map(|e| e.chunk.text.split_whitespace().collect::<BTreeSet<_>>())
        .collect::<Vec<_>>();
    let mut sum = 0.;
    let mut n = 0;
    for (i, s) in sets.iter().enumerate() {
        for other in &sets[..i] {
            sum += s.intersection(other).count() as f64 / s.union(other).count().max(1) as f64;
            n += 1
        }
    }
    sum / (n as f64).max(1.)
}
pub fn matrix(idx: &Index, s: Sample, corpus: &str) -> Result<Row> {
    let l = limits();
    let q = &s.query;
    let b = budget(&s);
    let hits = idx.rank(Mode::Lexical, q, None, &l, &mut Default::default())?;
    let available = room(q, b, &l)?;
    let eligible = mask(&l, available, hits.len());
    ensure!(
        eligible.contains(&true),
        "no eligible selector for generated query"
    );
    let t = Instant::now();
    let x = features(idx, q, &hits, available)?;
    let feature_ns = t.elapsed().as_nanos();
    let mut cells = vec![];
    for i in 0..8 {
        let (lim, opt) = if i == 7 {
            (l.clone(), Options::default())
        } else if eligible[i] {
            apply(ACTIONS[i], &l)
        } else {
            cells.push(None);
            continue;
        };
        let selection = idx.optimize(&hits, q, &lim, b, &opt, Default::default())?;
        let report = selection.report;
        let selected: Vec<_> = selection
            .documents
            .iter()
            .map(|e| e.chunk.path.clone())
            .collect();
        let found = selected.iter().filter(|p| s.required.contains(p)).count();
        let bytes = report.cost.evidence;
        let outcome = Outcome::new(
            s.target,
            (found, s.required.len(), selected.len()),
            bytes,
            available,
            report.abstain,
        )?;
        cells.push(Some(ResultCell {
            selected,
            bytes,
            prompt: selection.prompt.len(),
            redundancy: redundant(&selection.documents),
            sufficiency: format!("{:?}", report.sufficiency),
            outcome,
            ns: report.total_ns,
        }));
    }
    Ok(Row {
        query_hash: ir::hash(q),
        ranking: fingerprint(&hits),
        hits,
        corpus: corpus.into(),
        sample: s,
        eligible,
        x,
        feature_ns,
        cells,
    })
}
pub fn digest(rows: &[Row]) -> Result<String> {
    let mut stable = rows.to_vec();
    for r in &mut stable {
        r.feature_ns = 0;
        for c in r.cells.iter_mut().flatten() {
            c.ns = 0
        }
    }
    Ok(ir::hash(serde_json::to_vec(&stable)?))
}
pub fn dataset(dir: &Path, cancel: &Cancellation) -> Result<Value> {
    fs::create_dir_all(dir.parent().unwrap_or(Path::new(".")))?;
    fs::create_dir(dir)?;
    let mut splits = json!({});
    let mut seen = BTreeSet::new();
    let mut groups = BTreeSet::new();
    for (i, (name, n)) in SETS.into_iter().enumerate() {
        let (docs, tasks) = generate(i, n)?;
        let root = dir.join(name);
        fs::create_dir(&root)?;
        for (j, doc) in docs.iter().enumerate() {
            fs::write(root.join(source(j)), doc)?
        }
        let path = db(dir, name);
        let report = ir::Build {
            root: &root,
            path: &path,
            corpus: name,
            settings: ir::Settings {
                chunk_bytes: 4096,
                ..Default::default()
            },
            provider: None,
            dry: false,
            rebuild: false,
        }
        .run(|| {
            ensure!(!cancel.requested(), "cancelled");
            Ok(())
        })?;
        ensure!(
            report.committed && report.failed == 0,
            "policy indexing failed"
        );
        let idx = Index::open(&path, None)?;
        ensure!(idx.chunks.len() == docs.len(), "unexpected chunk count");
        let corpus = fingerprint(&docs);
        let mut log = File::create_new(dir.join(format!("{name}.jsonl")))?;
        let mut rows = vec![];
        let mut local = BTreeSet::new();
        for s in tasks {
            ensure!(!cancel.requested(), "cancelled");
            ensure!(
                seen.insert(s.query.clone()) && !groups.contains(&s.group),
                "split overlap"
            );
            local.insert(s.group.clone());
            let r = matrix(&idx, s, &corpus)?;
            line(&mut log, &r)?;
            rows.push(r)
        }
        groups.extend(local);
        splits[name] = json!({"hash":digest(&rows)?,"corpus":corpus,"count":rows.len()});
    }
    let v = json!({"version":1,"splits":splits,"dataset":fingerprint(&splits),"selector":ir::policy::identity(),"seed":42,"reward":DEFAULT});
    write_json(&dir.join("dataset.json"), &v)?;
    Ok(v)
}
pub fn load(dir: &Path, name: &str) -> Result<Vec<Row>> {
    let meta: Value = serde_json::from_slice(&fs::read(dir.join("dataset.json"))?)?;
    ensure!(
        meta["version"] == 1
            && meta["selector"] == ir::policy::identity()
            && meta["dataset"] == fingerprint(&meta["splits"]),
        "dataset version mismatch"
    );
    let file = File::open(dir.join(format!("{name}.jsonl")))?;
    ensure!(
        file.metadata()?.len() < 64 * 1024 * 1024,
        "dataset too large"
    );
    let rows: Vec<Row> = std::io::BufReader::new(file)
        .lines()
        .map(|l| Ok(serde_json::from_str(&l?)?))
        .collect::<Result<_>>()?;
    ensure!(
        !rows.is_empty() && meta["splits"][name]["hash"] == digest(&rows)?,
        "dataset fingerprint mismatch"
    );
    for r in &rows {
        ensure!(
            r.cells.len() == 8
                && r.cells[7].is_some()
                && r.eligible.contains(&true)
                && r.choices().all(|i| r.cells[i].is_some())
                && r.ranking == fingerprint(&r.hits),
            "invalid matrix"
        )
    }
    Ok(rows)
}
#[cfg(test)]
mod tests {
    use super::*;
    use ir::policy::Frozen;
    #[test]
    fn splits_are_disjoint() -> Result<()> {
        let mut all = BTreeSet::new();
        let mut questions = BTreeSet::new();
        for (i, (_, n)) in SETS.into_iter().enumerate() {
            let (_, rows) = generate(i, n)?;
            let mut groups = BTreeSet::new();
            for s in rows {
                assert!(!all.contains(&s.group));
                groups.insert(s.group);
                assert!(questions.insert(s.query));
            }
            all.extend(groups);
        }
        assert_eq!(questions.len(), 907);
        Ok(())
    }
    #[test]
    fn frozen_search_and_feature_boundary() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().join("docs");
        fs::create_dir(&root)?;
        let (docs, tasks) = generate(4, 0)?;
        for (i, d) in docs.iter().enumerate() {
            fs::write(root.join(source(i)), d)?;
        }
        let path = db(tmp.path(), "manual");
        ir::Build {
            root: &root,
            path: &path,
            corpus: "manual",
            settings: Default::default(),
            provider: None,
            dry: false,
            rebuild: false,
        }
        .run(|| Ok(()))?;
        let idx = Index::open(&path, None)?;
        let s = tasks[0].clone();
        let q = &s.query;
        let r = matrix(&idx, s.clone(), "manual")?;
        let mut pair = r.clone();
        pair.cells[0].as_mut().unwrap().outcome =
            Outcome::new(Target::Facts, (0, 1, 1), 10, 10, false)?;
        pair.cells[1].as_mut().unwrap().outcome =
            Outcome::new(Target::Facts, (1, 1, 1), 5, 10, false)?;
        let stats = evaluate::paired(&[pair], &[0], &[1]);
        assert!((stats["delta"].as_f64().unwrap() - 0.95).abs() < 1e-10);
        assert_eq!(stats["coverage_pp"], 100.);
        assert!(stats["ci95"].is_null());
        let mut changed = s.clone();
        changed.required.clear();
        changed.target = Target::Unsupported;
        changed.answer = vec!["secret".into()];
        let other = matrix(&idx, changed, "manual")?;
        assert_eq!((r.x, &r.ranking), (other.x, &other.ranking));
        let x = features(&idx, "é ABC42 72", &[], 0)?;
        assert_eq!((x[2], x[3], x[8]), (1., 1., 0.));
        assert!(features(&idx, &"x".repeat(8193), &[], 10).is_err());
        let mut h = vec![r.hits[0].clone(); 2];
        assert_eq!(features(&idx, q, &h, 10)?[11], 0.);
        h[1].score = f64::NAN;
        assert!(features(&idx, q, &h, 10).is_err());
        let mut l = limits();
        assert_eq!(mask(&l, 10, 0), [false; 7]);
        l.top_k = 1;
        assert_eq!(
            mask(&l, 8193, 20),
            [true, false, false, true, true, false, true]
        );
        let mut cfg = Config::load(None, |_| None, &[], false)?.0;
        cfg.graph.max_input_bytes = s.budget;
        cfg.inference.max_output_tokens = 48;
        let obs = Observation {
            x: r.x,
            rewards: [Some(1.); 7],
        };
        let model = Artifact::new(
            Ridge::fit(&[obs], N, 1.)?,
            ir::policy::identity(),
            fingerprint(&1),
            fingerprint(&2),
            "local".into(),
            0.,
        );
        let predict = |row: &Row| model.ridge.decide(&row.x, row.eligible, Some(0.));
        assert_eq!(predict(&r)?.scores, predict(&other)?.scores);
        let execute = |shadow: Option<bool>, context| {
            aether_execution::Retrieval {
                index: &idx,
                provider: None,
                limits: limits(),
                mode: Mode::Lexical,
                ask: false,
                context,
                memory: None,
                frozen: shadow.map(|shadow| Frozen {
                    model: model.clone(),
                    shadow,
                }),
            }
            .run(
                q,
                &cfg,
                &Cancellation::default(),
                &mut |_, _| panic!("inference"),
                Instant::now(),
            )
        };
        let baseline = execute(None, None);
        let shadow = execute(Some(true), None);
        assert!(baseline.trace.advice.is_none() && shadow.trace.advice.is_some());
        assert_eq!(baseline.output, shadow.output);
        let learned = execute(Some(false), None);
        assert_eq!(learned.status, aether_execution::Status::Completed);
        assert_eq!(learned.trace.calls, 0);
        assert!(learned.trace.advice.unwrap().decision.selected.is_some());
        assert_eq!(
            execute(Some(false), Some(Options::default())).status,
            aether_execution::Status::Rejected
        );
        Ok(())
    }
}
