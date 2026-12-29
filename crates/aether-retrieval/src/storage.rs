use crate::{EmbeddingProvider, Metadata, hash, validate_vector};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::Read,
    path::{Path, PathBuf},
    time::{Instant, SystemTime, UNIX_EPOCH},
};
pub type Provider<'a> = Option<&'a dyn EmbeddingProvider>;
const SCHEMA: u32 = 1;
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub extensions: Vec<String>,
    pub max_file_bytes: usize,
    pub max_documents: usize,
    pub max_chunks: usize,
    pub chunk_bytes: usize,
    pub overlap_bytes: usize,
    pub tokens: usize,
    pub overlap_tokens: usize,
    pub batch: usize,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            extensions: "txt md rs py json toml csv"
                .split_whitespace()
                .map(str::to_owned)
                .collect(),
            max_file_bytes: 2097152,
            max_documents: 10000,
            max_chunks: 50000,
            chunk_bytes: 1024,
            overlap_bytes: 128,
            tokens: 180,
            overlap_tokens: 26,
            batch: 4,
        }
    }
}
impl Settings {
    fn validate(&self, p: Provider) -> Result<()> {
        ensure!(
            (16..=16384).contains(&self.chunk_bytes)
                && self.overlap_bytes <= self.chunk_bytes / 2
                && (1..=32).contains(&self.batch)
                && (1..=10000).contains(&self.max_documents)
                && (1..=50000).contains(&self.max_chunks)
                && (1..=16777216).contains(&self.max_file_bytes),
            "invalid ingestion limits"
        );
        ensure!(
            self.tokens >= 4 && self.overlap_tokens <= self.tokens / 2,
            "invalid token limits"
        );
        if let Some(p) = p {
            p.metadata().validate()?;
            ensure!(
                self.tokens < p.metadata().max_tokens,
                "chunk target must be below model limit"
            )
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Document {
    pub id: String,
    pub version: String,
    pub path: String,
    pub kind: String,
    pub bytes: usize,
    pub modified: Option<u64>,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Chunk {
    pub id: String,
    pub document: String,
    pub version: String,
    pub ordinal: usize,
    pub path: String,
    pub start: usize,
    pub end: usize,
    pub first_line: usize,
    pub last_line: usize,
    pub text: String,
    pub digest: String,
    pub tokens: Option<usize>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub schema: u32,
    pub corpus: String,
    pub fingerprint: String,
    pub settings: Settings,
    pub embedding: Option<Metadata>,
    pub compatibility: String,
    pub documents: usize,
    pub chunks: usize,
    pub updated: u64,
    pub generation: u64,
}
#[derive(Debug, Serialize, Default)]
pub struct Report {
    pub indexed: usize,
    pub unchanged: usize,
    pub deleted: usize,
    pub skipped: usize,
    pub failed: usize,
    pub duplicates: usize,
    pub reused_chunks: usize,
    pub new_chunks: usize,
    pub embedded: usize,
    pub batches: usize,
    pub padded_tokens: usize,
    pub input_tokens: usize,
    pub scan_us: u128,
    pub chunk_us: u128,
    pub embedding_us: u128,
    pub persist_us: u128,
    pub total_us: u128,
    pub committed: bool,
}
fn fingerprint(meta: &Option<Metadata>, cfg: &Settings) -> Result<String> {
    Ok(hash(serde_json::to_vec(&(
        SCHEMA,
        meta,
        cfg,
        "paragraph-v1",
    ))?))
}
fn chunk_id(doc: &Document, ord: usize, start: usize, end: usize, digest: &str) -> String {
    hash(format!(
        "{}:{}:{ord}:{start}:{end}:{digest}",
        doc.id, doc.version
    ))
}
fn chunks(doc: &Document, s: &str, c: &Settings, p: Provider, limit: usize) -> Result<Vec<Chunk>> {
    let mut out = vec![];
    let mut start = 0;
    let breaks: Vec<_> = s.match_indices('\n').map(|(i, _)| i + 1).collect();
    while start < s.len() {
        let mut end = s.floor_char_boundary((start + c.chunk_bytes).min(s.len()));
        let measure = |a: usize, b: usize| -> Result<usize> {
            if let Some(p) = p
                && !s[a..b].trim().is_empty()
            {
                return p.tokens(&s[a..b], false);
            }
            Ok(0)
        };
        if measure(start, end)? > c.tokens {
            let (mut lo, mut hi) = (start, end);
            while hi - lo > 4 {
                let mid = s
                    .floor_char_boundary((lo + hi) / 2)
                    .max(s.ceil_char_boundary(lo + 1));
                if mid >= hi {
                    break;
                }
                if measure(start, mid)? <= c.tokens {
                    lo = mid
                } else {
                    hi = mid
                }
            }
            end = lo;
        }
        ensure!(end > start, "cannot fit a character into chunk budget");
        let n = breaks.partition_point(|&i| i <= start);
        let m = breaks.partition_point(|&i| i <= end);
        let mut line = None;
        for &i in &breaks[n..m] {
            let next = &s[i..];
            let heading = match doc.kind.as_str() {
                "md" => next.starts_with('#'),
                "rs" => ["fn ", "pub ", "struct ", "impl ", "enum "]
                    .iter()
                    .any(|prefix| next.starts_with(prefix)),
                "py" => next.starts_with("def ") || next.starts_with("class "),
                _ => false,
            };
            if heading && !s[start..i].trim().is_empty() {
                end = i;
                line = None;
                break;
            }
            if i - start >= (end - start) / 2 && end < s.len() {
                line = Some(i);
                if next.starts_with('\n') || next.starts_with("\r\n") {
                    break;
                }
            }
        }
        if let Some(i) = line {
            end = i
        } else if end < s.len()
            && !s[..end].ends_with('\n')
            && let Some((j, _)) = s[start..end].rmatch_indices(char::is_whitespace).next()
            && j > (end - start) / 2
        {
            end = start + j
        }
        let text = &s[start..end];
        if !text.trim().is_empty() {
            ensure!(out.len() < limit, "chunk limit exceeded");
            let count = measure(start, end)?;
            ensure!(count <= c.tokens, "chunk exceeds token limit");
            let digest = hash(text);
            let ordinal = out.len();
            out.push(Chunk {
                id: chunk_id(doc, ordinal, start, end, &digest),
                document: doc.id.clone(),
                version: doc.version.clone(),
                ordinal,
                path: doc.path.clone(),
                start,
                end,
                first_line: n + 1,
                last_line: 1 + breaks.partition_point(|&i| i < end),
                text: text.into(),
                digest,
                tokens: p.map(|_| count),
            });
        }
        if end == s.len() {
            break;
        }
        let mut next = end;
        if !text.ends_with('\n') {
            let min = start + (end - start).div_ceil(2);
            next = s.ceil_char_boundary(end.saturating_sub(c.overlap_bytes).max(min));
            if p.is_some() {
                while next < end && measure(next, end)? > c.overlap_tokens {
                    next = s.ceil_char_boundary((end + next).div_ceil(2))
                }
            }
            if let Some((j, ch)) = s[next..end].match_indices(char::is_whitespace).next() {
                next += j + ch.len()
            }
        }
        start = next;
    }
    Ok(out)
}
pub(crate) fn link(md: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        md.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        md.is_symlink()
    }
}
fn excluded(path: &Path) -> bool {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    name.starts_with('.')
        || matches!(
            name.as_str(),
            "target"
                | "node_modules"
                | "__pycache__"
                | "models"
                | "weights"
                | "model"
                | "indexes"
                | "results"
                | "agents.md"
                | "id_rsa"
                | "credentials"
                | "credentials.json"
                | "secrets.toml"
                | "appdata"
                | "windows"
                | "private"
                | "venv"
        )
        || name.ends_with(".pem")
        || name.ends_with(".key")
        || name.contains(".env")
}
fn scan(root: &Path, c: &Settings, r: &mut Report) -> Result<BTreeMap<String, (Document, String)>> {
    ensure!(
        root.is_dir() && root.parent().is_some(),
        "select a corpus directory"
    );
    for key in ["USERPROFILE", "HOME", "SystemRoot"] {
        if let Some(path) = std::env::var_os(key) {
            ensure!(
                fs::canonicalize(path).ok().as_deref() != Some(root),
                "refusing home or system root"
            )
        }
    }
    ensure!(
        !excluded(root)
            && !root
                .ancestors()
                .any(|p| p.file_name().is_some_and(|n| matches!(
                    n.to_string_lossy().to_ascii_lowercase().as_str(),
                    ".ssh"
                        | ".aws"
                        | ".codex"
                        | ".git"
                        | "firefox"
                        | "chrome"
                        | "edge"
                        | "bravesoftware"
                        | "mozilla"
                        | "windows"
                        | "user data"
                        | "credentials"
                ))),
        "excluded corpus root"
    );
    let mut docs = BTreeMap::new();
    let mut total = 0;
    let mut hashes = HashSet::new();
    let walker = ignore::WalkBuilder::new(root)
        .require_git(false)
        .follow_links(false)
        .max_depth(Some(64))
        .filter_entry(|entry| {
            entry.depth() == 0
                || (!excluded(entry.path())
                    && !fs::symlink_metadata(entry.path()).is_ok_and(|m| link(&m)))
        })
        .build();
    for item in walker {
        let entry = match item {
            Ok(x) => x,
            Err(_) => {
                r.failed += 1;
                continue;
            }
        };
        if entry.error().is_some() {
            r.failed += 1;
            continue;
        }
        let path = entry.path();
        if entry.file_type().is_some_and(|t| t.is_dir()) {
            ensure!(entry.depth() < 64, "directory depth limit");
            continue;
        }
        let kind = path
            .extension()
            .and_then(|x| x.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !c.extensions.contains(&kind) || !entry.file_type().is_some_and(|t| t.is_file()) {
            r.skipped += 1;
            continue;
        }
        let read = || -> Result<Option<(Document, String)>> {
            let md = fs::symlink_metadata(path)?;
            ensure!(
                !link(&md) && path.canonicalize()?.starts_with(root),
                "outside corpus"
            );
            if md.len() > c.max_file_bytes as u64 {
                return Ok(None);
            }
            let mut s = String::new();
            fs::File::open(path)?
                .take(c.max_file_bytes as u64 + 1)
                .read_to_string(&mut s)?;
            ensure!(
                s.len() == md.len() as usize && !s.contains('\0'),
                "binary or changed source"
            );
            if s.trim().is_empty() {
                return Ok(None);
            }
            let path = path
                .strip_prefix(root)?
                .to_str()
                .context("non UTF8 path")?
                .replace('\\', "/");
            Ok(Some((
                Document {
                    id: hash(&path),
                    version: hash(&s),
                    path,
                    kind,
                    bytes: s.len(),
                    modified: md
                        .modified()
                        .ok()
                        .and_then(|x| x.duration_since(UNIX_EPOCH).ok())
                        .map(|x| x.as_secs()),
                },
                s,
            )))
        };
        match read() {
            Ok(Some((doc, s))) => {
                total += s.len();
                ensure!(
                    total <= 128 * 1024 * 1024 && docs.len() < c.max_documents,
                    "corpus limit exceeded"
                );
                if !hashes.insert(doc.version.clone()) {
                    r.duplicates += 1
                }
                ensure!(
                    docs.insert(doc.id.clone(), (doc, s)).is_none(),
                    "ambiguous path"
                )
            }
            Ok(None) => r.skipped += 1,
            Err(_) => r.failed += 1,
        }
    }
    Ok(docs)
}
fn reader(path: &Path) -> Result<Connection> {
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).context("open index")
}
fn manifest(db: &Connection) -> Result<Manifest> {
    let json: String = db.query_row("SELECT data FROM manifest", [], |row| row.get(0))?;
    let m: Manifest = serde_json::from_str(&json)?;
    ensure!(
        m.schema == SCHEMA
            && m.chunks <= m.settings.max_chunks
            && m.chunks <= 50000
            && m.documents <= 10000,
        "incompatible index schema or configuration; rebuild"
    );
    m.settings.validate(None)?;
    Ok(m)
}
pub fn info(path: &Path) -> Result<Manifest> {
    manifest(&reader(path)?)
}
pub fn source(path: &Path) -> Result<PathBuf> {
    Ok(PathBuf::from(reader(path)?.query_row(
        "SELECT root FROM manifest",
        [],
        |row| row.get::<_, String>(0),
    )?))
}
fn decode(blob: &[u8], dim: usize) -> Result<Vec<f32>> {
    ensure!(blob.len() == dim * 4, "invalid vector byte length; rebuild");
    let v = blob
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect::<Vec<_>>();
    validate_vector(&v, dim)?;
    Ok(v)
}
type Docs = BTreeMap<String, Document>;
fn corpus_hash(docs: &Docs) -> Result<String> {
    Ok(hash(serde_json::to_vec(
        &docs
            .values()
            .map(|d| (&d.path, &d.version))
            .collect::<Vec<_>>(),
    )?))
}
pub(crate) fn read(path: &Path, p: Provider) -> Result<(Manifest, Docs, Vec<Chunk>, Vec<f32>)> {
    let mut db = reader(path)?;
    let db = db.transaction()?;
    let m = manifest(&db)?;
    if let Some(p) = p {
        p.metadata().validate()?;
        ensure!(
            m.embedding.as_ref() == Some(p.metadata())
                && m.compatibility == fingerprint(&m.embedding, &m.settings)?,
            "incompatible embedding metadata or lexical-only index; rebuild explicitly"
        )
    }
    let mut docs = Docs::new();
    let mut q = db.prepare("SELECT data FROM documents ORDER BY id")?;
    for row in q.query_map([], |row| row.get::<_, String>(0))? {
        let d: Document = serde_json::from_str(&row?)?;
        ensure!(
            d.id == hash(&d.path) && docs.len() < m.documents,
            "invalid document"
        );
        docs.insert(d.id.clone(), d);
    }
    ensure!(
        docs.len() == m.documents && corpus_hash(&docs)? == m.fingerprint,
        "corrupt corpus"
    );
    let mut chunks = vec![];
    let mut vectors = vec![];
    let mut seen = HashSet::new();
    let mut stmt = db.prepare(if p.is_some() {
        "SELECT data,id,doc,vec,checksum FROM chunks ORDER BY id"
    } else {
        "SELECT data,id,doc FROM chunks ORDER BY id"
    })?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let ch: Chunk = serde_json::from_str(row.get_ref(0)?.as_str()?)?;
        let doc = docs.get(&ch.document).context("orphan")?;
        ensure!(
            chunks.len() < m.chunks
                && row.get_ref(1)?.as_str()? == ch.id
                && row.get_ref(2)?.as_str()? == ch.document
                && ch.path == doc.path
                && ch.version == doc.version
                && ch.start < ch.end
                && ch.end <= doc.bytes
                && ch.end - ch.start == ch.text.len()
                && ch.digest == hash(&ch.text)
                && ch.first_line >= 1
                && Some(ch.last_line)
                    == ch
                        .first_line
                        .checked_add(ch.text.lines().count().saturating_sub(1))
                && ch.id == chunk_id(doc, ch.ordinal, ch.start, ch.end, &ch.digest)
                && seen.insert(ch.id.clone()),
            "corrupt chunk or stale version"
        );
        if let Some(p) = p {
            let blob = row.get_ref(3)?.as_blob()?;
            ensure!(
                blob.len() == p.metadata().dimension * 4 && row.get_ref(4)?.as_str()? == hash(blob),
                "invalid vector storage; rebuild"
            );
            vectors.extend(decode(blob, p.metadata().dimension)?);
        }
        chunks.push(ch);
    }
    ensure!(chunks.len() == m.chunks, "incomplete index");
    Ok((m, docs, chunks, vectors))
}
pub struct Build<'a> {
    pub root: &'a Path,
    pub path: &'a Path,
    pub corpus: &'a str,
    pub settings: Settings,
    pub provider: Provider<'a>,
    pub dry: bool,
    pub rebuild: bool,
}
impl Build<'_> {
    pub fn run(&self, check: impl Fn() -> Result<()>) -> Result<Report> {
        let clock = Instant::now();
        let p = self.provider;
        let cfg = &self.settings;
        cfg.validate(p)?;
        check()?;
        let root = self.root.canonicalize()?;
        let mut report = Report::default();
        let mut old = Docs::new();
        let mut keep = HashMap::new();
        let mut generation = 0;
        let mut counts = HashMap::new();
        if self.path.exists() && !self.rebuild {
            let (m, docs, ch, vecs) = read(self.path, p)?;
            ensure!(
                source(self.path)? == root
                    && m.corpus == self.corpus
                    && m.settings == *cfg
                    && m.embedding.is_some() == p.is_some(),
                "corpus or configuration changed; explicitly rebuild"
            );
            old = docs;
            generation = m.generation;
            for (i, x) in ch.iter().enumerate() {
                *counts.entry(x.document.clone()).or_insert(0usize) += 1;
                if let Some(p) = p {
                    let dim = p.metadata().dimension;
                    keep.insert(x.digest.clone(), vecs[i * dim..(i + 1) * dim].to_vec());
                }
            }
        }
        let t = Instant::now();
        let docs = scan(&root, cfg, &mut report)?;
        report.scan_us = t.elapsed().as_micros();
        if report.failed > 0 {
            report.total_us = clock.elapsed().as_micros();
            return Ok(report);
        }
        let t = Instant::now();
        let mut changed = vec![];
        let mut fresh = Docs::new();
        let mut remove = HashSet::new();
        report.deleted = old.keys().filter(|id| !docs.contains_key(*id)).count();
        for (id, prev) in &old {
            if docs
                .get(id)
                .is_none_or(|(doc, _)| doc.version != prev.version)
            {
                remove.insert(id.clone());
            } else {
                report.reused_chunks += counts.get(id).copied().unwrap_or_default();
            }
        }
        ensure!(report.reused_chunks <= cfg.max_chunks, "chunk limit");
        for (id, (doc, s)) in docs {
            check()?;
            if old.contains_key(&id) && !remove.contains(&id) {
                report.unchanged += 1
            } else {
                report.indexed += 1;
                changed.extend(chunks(
                    &doc,
                    &s,
                    cfg,
                    p,
                    cfg.max_chunks - report.reused_chunks - changed.len(),
                )?);
            }
            fresh.insert(id, doc);
        }
        report.new_chunks = changed.len();
        report.chunk_us = t.elapsed().as_micros();
        if self.dry {
            report.total_us = clock.elapsed().as_micros();
            return Ok(report);
        }
        let t = Instant::now();
        if let Some(p) = p {
            let mut missing = HashSet::new();
            let unique = changed
                .iter()
                .filter(|ch| !keep.contains_key(&ch.digest) && missing.insert(ch.digest.clone()))
                .collect::<Vec<_>>();
            for batch in unique.chunks(cfg.batch) {
                check()?;
                let texts = batch.iter().map(|ch| ch.text.clone()).collect::<Vec<_>>();
                let result = p.passages(&texts)?;
                ensure!(result.len() == batch.len(), "wrong batch length");
                let lengths = batch
                    .iter()
                    .map(|ch| ch.tokens.unwrap())
                    .collect::<Vec<_>>();
                report.padded_tokens += lengths.iter().max().unwrap() * lengths.len();
                report.input_tokens += lengths.iter().sum::<usize>();
                for (ch, v) in batch.iter().zip(result) {
                    validate_vector(&v, p.metadata().dimension)?;
                    keep.insert(ch.digest.clone(), v);
                    report.embedded += 1
                }
                report.batches += 1;
            }
        }
        report.embedding_us = t.elapsed().as_micros();
        let t = Instant::now();
        check()?;
        let embedding = p.map(|x| x.metadata().clone());
        let m = Manifest {
            schema: SCHEMA,
            corpus: self.corpus.into(),
            fingerprint: corpus_hash(&fresh)?,
            compatibility: fingerprint(&embedding, cfg)?,
            settings: cfg.clone(),
            embedding,
            documents: fresh.len(),
            chunks: report.new_chunks + report.reused_chunks,
            updated: SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(),
            generation: generation.checked_add(1).context("generation overflow")?,
        };
        let mut db = Connection::open(self.path)?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if generation > 0 {
            ensure!(
                manifest(&tx)?.generation == generation,
                "index changed during scan"
            )
        } else {
            if self.rebuild {
                tx.execute_batch("DROP TABLE IF EXISTS chunks; DROP TABLE IF EXISTS documents; DROP TABLE IF EXISTS manifest;")?
            }
            tx.execute_batch("CREATE TABLE manifest(data TEXT,root TEXT);CREATE TABLE documents(id TEXT PRIMARY KEY,data TEXT);CREATE TABLE chunks(id TEXT PRIMARY KEY,doc TEXT,data TEXT,vec BLOB,checksum TEXT);CREATE INDEX by_doc ON chunks(doc);")?;
        }
        for id in &remove {
            tx.execute("DELETE FROM chunks WHERE doc=?", [id])?;
            tx.execute("DELETE FROM documents WHERE id=?", [id])?;
        }
        for (id, d) in &fresh {
            if !old.contains_key(id) || remove.contains(id) {
                tx.execute(
                    "INSERT INTO documents VALUES(?,?)",
                    params![id, serde_json::to_string(d)?],
                )?;
            }
        }
        for ch in changed {
            let blob = keep
                .get(&ch.digest)
                .map(|v| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<_>>());
            let checksum = blob.as_ref().map(hash);
            tx.execute(
                "INSERT INTO chunks VALUES(?,?,?,?,?)",
                params![
                    ch.id,
                    ch.document,
                    serde_json::to_string(&ch)?,
                    blob,
                    checksum
                ],
            )?;
        }
        tx.execute("DELETE FROM manifest", [])?;
        tx.execute(
            "INSERT INTO manifest VALUES(?,?)",
            params![
                serde_json::to_string(&m)?,
                root.to_str().context("invalid root")?
            ],
        )?;
        check()?;
        tx.commit()?;
        report.committed = true;
        report.persist_us = t.elapsed().as_micros();
        report.total_us = clock.elapsed().as_micros();
        Ok(report)
    }
}
