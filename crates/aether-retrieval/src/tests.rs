use super::*;
use anyhow::Result;
use std::{cell::Cell, fs, path::Path};
struct Mock(Metadata);
fn mock() -> Mock {
    Mock(Metadata {
        provider: "test".into(),
        version: "1".into(),
        revision: "fixed".into(),
        model: "fixture".into(),
        model_revision: "1".into(),
        artifacts: "x".into(),
        tokenizer: "y".into(),
        dimension: 2,
        max_tokens: 256,
        roles: "raw".into(),
        backend: "test".into(),
        representation: "unit".into(),
    })
}
impl EmbeddingProvider for Mock {
    fn metadata(&self) -> &Metadata {
        &self.0
    }
    fn tokens(&self, s: &str, _: bool) -> Result<usize> {
        Ok(s.split_whitespace().count() + 2)
    }
    fn query(&self, t: &str) -> Result<Vec<f32>> {
        Ok(if t.contains("left") {
            vec![-1., 0.]
        } else if t.contains("up") {
            vec![0., 1.]
        } else {
            vec![1., 0.]
        })
    }
    fn passages(&self, s: &[String]) -> Result<Vec<Vec<f32>>> {
        s.iter().map(|t| self.query(t)).collect()
    }
}
fn setup() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("corpus");
    fs::create_dir(&root).unwrap();
    let db = d.path().join("i.sqlite");
    (d, root, db)
}
fn build<'a>(root: &'a Path, path: &'a Path, p: Provider<'a>) -> Build<'a> {
    Build {
        root,
        path,
        corpus: "demo",
        provider: p,
        dry: false,
        rebuild: false,
        settings: Default::default(),
    }
}
#[test]
fn unit_vectors_and_order() -> Result<()> {
    for v in [[0., 0.], [0., 2.], [f32::NAN, 1.], [1., f32::INFINITY]] {
        assert!(validate_vector(&v, 2).is_err())
    }
    assert!(validate_vector(&[1.], 2).is_err());
    let (_d, r, path) = setup();
    let p = mock();
    for name in ["up", "left", "right", "right2"] {
        fs::write(r.join(format!("{name}.md")), name)?
    }
    let b = build(&r, &path, Some(&p));
    assert_eq!(b.run(|| Ok(()))?.embedded, 4);
    let index = Index::open(&path, Some(&p))?;
    let mut cfg = Limits::default();
    let rank = |c: &Limits| index.rank(Mode::Dense, "right", Some(&p), c, &mut Times::default());
    let all = rank(&cfg)?;
    assert_eq!(
        all.iter().map(|h| h.score).collect::<Vec<_>>(),
        [1., 1., 0., -1.]
    );
    assert!(all[0].index < all[1].index);
    cfg.candidates = 2;
    cfg.top_k = 2;
    assert_eq!(rank(&cfg)?, all[..2]);
    assert!(
        index
            .component(1, "", Some(&p), &cfg, &mut Times::default())
            .is_err()
    );
    Ok(())
}
#[test]
fn scan_update_rollback_and_compatibility() -> Result<()> {
    let (_d, r, path) = setup();
    let p = mock();
    let mut b = build(&r, &path, Some(&p));
    b.dry = true;
    assert!(!b.run(|| Ok(()))?.committed && !path.exists());
    b.dry = false;
    b.run(|| Ok(()))?;
    fs::create_dir(r.join("target"))?;
    fs::write(r.join("target/x.txt"), "hidden")?;
    fs::write(r.join(".gitignore"), "ignored.txt")?;
    fs::write(r.join("ignored.txt"), "hidden")?;
    fs::write(r.join("empty.md"), " ")?;
    fs::write(r.join("bad.bin"), "test")?;
    for name in ["first.txt", "second.rs"] {
        fs::write(r.join(name), "up")?
    }
    let report = b.run(|| Ok(()))?;
    assert_eq!(
        (report.indexed, report.duplicates, report.embedded),
        (2, 1, 1)
    );
    let index = Index::open(&path, Some(&p))?;
    assert_eq!(index.chunks.len(), 2);
    assert_eq!(b.run(|| Ok(()))?.embedded, 0);
    fs::write(r.join("first.txt"), "left")?;
    fs::remove_file(r.join("second.rs"))?;
    let n = Cell::new(0);
    assert!(
        b.run(|| {
            n.set(n.get() + 1);
            anyhow::ensure!(n.get() < 5, "stop");
            Ok(())
        })
        .is_err()
    );
    assert_eq!(info(&path)?.fingerprint, index.manifest.fingerprint);
    let report = b.run(|| Ok(()))?;
    assert_eq!((report.deleted, report.embedded), (1, 1));
    assert_eq!(Index::open(&path, None)?.chunks[0].text, "left");
    fs::write(r.join("bad.txt"), [255])?;
    assert_eq!(b.run(|| Ok(()))?.failed, 1);
    let mut other = mock();
    other.0.artifacts = "different".into();
    assert!(Index::open(&path, Some(&other)).is_err());
    other.0.dimension = 0;
    assert!(other.0.validate().is_err());
    let db = rusqlite::Connection::open(&path)?;
    db.execute("UPDATE chunks SET vec=x'ff'", [])?;
    assert!(Index::open(&path, Some(&p)).is_err());
    assert!(Index::open(&path, None).is_ok());
    db.execute("UPDATE manifest SET data='{}'", [])?;
    assert!(info(&path).is_err());
    Ok(())
}
#[test]
fn unicode_overlap_and_evidence() -> Result<()> {
    let (_d, r, path) = setup();
    let text = format!("# Title\nexecute_until\n\n# Next\n{}", "日本語".repeat(50));
    fs::write(r.join("note.md"), &text)?;
    fs::write(r.join("large.txt"), "x".repeat(700))?;
    let mut b = build(&r, &path, None);
    b.settings.max_file_bytes = 600;
    b.settings.chunk_bytes = 64;
    b.settings.overlap_bytes = 12;
    b.run(|| Ok(()))?;
    let idx = Index::open(&path, None)?;
    assert_eq!(idx.manifest.documents, 1);
    let mut chunks = idx.chunks.clone();
    chunks.sort_by_key(|c| c.ordinal);
    assert!(chunks.windows(2).any(|v| v[1].start < v[0].end));
    for ch in &chunks {
        assert_eq!(ch.text, text[ch.start..ch.end]);
        assert!(ch.text.len() <= 64)
    }
    assert_eq!(idx.chunks, Index::open(&path, None)?.chunks);
    let mut l = Limits::default();
    for word in ["unknown", "execute"] {
        assert!(
            idx.rank(Mode::Identifier, word, None, &l, &mut Times::default())?
                .is_empty()
        )
    }
    let h = idx.rank(
        Mode::Identifier,
        "EXECUTE_UNTIL",
        None,
        &l,
        &mut Times::default(),
    )?;
    assert_eq!(h[0].components[2].as_ref().unwrap().line, Some(2));
    let mut ev = idx.select(&h, &l)?;
    idx.verify(&ev)?;
    assert!(citations("result [S1]", &ev).valid);
    assert!(!citations("result [S2]", &ev).valid);
    assert!(!citations("none", &ev).covered);
    ev[0].chunk.version.clear();
    assert!(idx.verify(&ev).is_err());
    l.evidence_bytes = 1;
    assert!(idx.select(&h, &l)?.is_empty());
    Ok(())
}
#[test]
fn lexical_and_rrf() -> Result<()> {
    let (_d, r, path) = setup();
    fs::write(r.join("a.md"), "disk disk disk")?;
    fs::write(r.join("b.md"), "disk space check")?;
    build(&r, &path, None).run(|| Ok(()))?;
    let idx = Index::open(&path, None)?;
    let mut l = Limits::default();
    let h = idx.rank(Mode::Lexical, "disk", None, &l, &mut Times::default())?;
    assert_eq!(idx.chunks[h[0].index].path, "a.md");
    let lists = [
        vec![h[0].clone(), h[0].clone(), h[1].clone()],
        vec![h[1].clone()],
        vec![],
    ];
    let ranked = fuse(&lists, Mode::Hybrid, &l)?;
    assert_eq!(ranked[0].index, h[1].index);
    assert!((ranked[0].score - 1. / 61. - 1. / 62.).abs() < 1e-10);
    l.weights = [2., 0., 1.];
    assert_eq!(fuse(&lists, Mode::Hybrid, &l)?[0].score, 2. / 61.);
    Ok(())
}
#[test]
fn missing_weights_and_pin() {
    assert!(load(Path::new("does-not-exist"), "minilm").is_err());
    let manifest = include_str!("../Cargo.toml");
    let lock = include_str!("../../../Cargo.lock");
    assert!(manifest.contains("default = []") && manifest.contains("optional = true"));
    assert!(lock.contains("git+https://github.com/dns-king/vectra?rev=2b3eebde83d3f0c92749c63a2170ddc98d05f6bf#2b3eebde83d3f0c92749c63a2170ddc98d05f6bf"));
}
#[cfg(feature = "semantic-search")]
#[test]
#[ignore = "requires explicit local model directory"]
fn real_embeddings() -> Result<()> {
    let model = std::env::var("AETHER_TEST_KIND")?;
    let p = load(Path::new(&std::env::var("AETHER_TEST_MODEL")?), &model)?;
    assert_eq!(p.metadata().dimension, 384);
    assert!(p.query("").is_err());
    assert!(p.query(&"word ".repeat(700)).is_err());
    if model == "e5" {
        assert!(p.query("query: test").is_err());
        assert!(p.passages(&["passage: test".into()]).is_err())
    }
    let texts = [
        "A cat sleeps on the carpet.".into(),
        "Rust compiles a native program.".into(),
    ];
    let v = p.passages(&texts)?;
    let q = p.query("a sleeping kitten")?;
    let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>();
    assert!(dot(&q, &v[0]) > dot(&q, &v[1]));
    assert!(dot(&v[1], &p.passages(&texts[1..])?[0]) > 0.999);
    println!("{}", serde_json::to_string(p.metadata())?);
    Ok(())
}
