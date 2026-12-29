//! Explicit scoped records. No secondary text index or automatic writes from inference.
use crate::{Chunk, Index, hash};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Global,
    Project(String),
    Corpus(String),
    Session(String),
}
fn token(s: &str) -> bool {
    (1..=96).contains(&s.len())
        && s.bytes()
            .all(|x| x.is_ascii_alphanumeric() || b"_-.".contains(&x))
        && !matches!(s, "." | "..")
}
impl Scope {
    pub fn parse(name: &str, id: Option<&str>) -> Result<Self> {
        if name == "global" {
            ensure!(id.is_none(), "global takes no identifier");
            return Ok(Self::Global);
        }
        let id = id
            .filter(|x| token(x))
            .context("explicit scope identifier required")?
            .to_owned();
        Ok(match name {
            "project" => Self::Project(id),
            "corpus" => Self::Corpus(id),
            "session" => Self::Session(id),
            _ => anyhow::bail!("invalid scope"),
        })
    }
    fn encoded(&self) -> Result<String> {
        match self {
            Self::Global => (),
            Self::Project(x) | Self::Session(x) | Self::Corpus(x) => {
                ensure!(token(x), "invalid scope")
            }
        }
        Ok(serde_json::to_string(self)?)
    }
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Fact,
    Preference,
    Reference,
    Result,
    Note,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Reference {
    pub corpus: String,
    pub document: String,
    pub version: String,
    pub chunk: String,
    pub fingerprint: String,
}

// Resolve only index-owned paths. A memory record cannot choose a root.
impl Index {
    pub fn check_reference(&self, ch: &Chunk) -> Result<Status> {
        use std::{
            fs,
            io::{ErrorKind, Read},
            path::Component,
        };
        let root = crate::source(&self.database)?;
        ensure!(
            root.is_absolute() && root.is_dir() && root.canonicalize()? == root,
            "unavailable root"
        );
        let mut path = root.clone();
        for part in Path::new(&ch.path).components() {
            ensure!(
                matches!(part, Component::Normal(_)),
                "invalid reference path"
            );
            path.push(part);
            let md = match fs::symlink_metadata(&path) {
                Ok(md) => md,
                Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Status::Invalid),
                Err(e) => return Err(e.into()),
            };
            ensure!(!crate::storage::link(&md), "linked source");
        }
        ensure!(
            path.is_file() && path.canonicalize()?.starts_with(root),
            "unavailable source"
        );
        let mut data = Vec::new();
        fs::File::open(path)?
            .take(self.manifest.settings.max_file_bytes as u64 + 1)
            .read_to_end(&mut data)?;
        Ok(if hash(data) == ch.version {
            Status::Active
        } else {
            Status::Stale
        })
    }
}
impl Reference {
    pub fn new(index: &Index, ch: &Chunk) -> Self {
        Self {
            corpus: index.manifest.corpus.clone(),
            document: ch.document.clone(),
            version: ch.version.clone(),
            chunk: ch.id.clone(),
            fingerprint: ch.digest.clone(),
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Active,
    Expired,
    Stale,
    Invalid,
    Superseded,
    Unavailable,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Record {
    pub id: i64,
    pub schema: u32,
    pub version: u32,
    pub scope: Scope,
    pub key: String,
    pub value: String,
    pub fingerprint: String,
    pub kind: Kind,
    pub status: Status,
    pub reason: Option<String>,
    pub created: u64,
    pub modified: u64,
    pub expires: Option<u64>,
    pub source: Option<Reference>,
    pub admission: String,
    pub replaces: Option<i64>,
}
#[derive(Default, Debug, Serialize, Clone)]
pub struct Lookup {
    pub inspected: usize,
    pub retrieved: usize,
    pub stale: usize,
    pub unavailable: usize,
    pub duplicates: usize,
    pub conflicts: usize,
    pub elapsed_ns: u128,
    #[serde(skip)]
    pub(crate) records: Vec<Record>,
    #[serde(skip)]
    pub(crate) blocked: std::collections::HashSet<(String, String)>,
}
impl Lookup {
    pub fn records(&self) -> &[Record] {
        &self.records
    }
}
#[derive(Debug, Clone)]
pub struct Request {
    pub path: PathBuf,
    pub scope: Scope,
}
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
pub struct Store(Connection);
pub struct Entry {
    pub key: String,
    pub value: String,
    pub kind: Kind,
    pub scope: Scope,
    pub expires: Option<u64>,
    pub source: Option<Reference>,
    pub replaces: Option<i64>,
}
fn write(db: &Connection, r: &Record) -> Result<()> {
    db.execute(
        "UPDATE records SET data=?1 WHERE id=?2",
        params![serde_json::to_string(r)?, r.id],
    )?;
    Ok(())
}
fn read(db: &Connection, scope: Option<&Scope>) -> Result<Vec<Record>> {
    let mut stmt = db.prepare(
        "SELECT id,data FROM records WHERE ?1 IS NULL OR scope=?1 ORDER BY id LIMIT 1001",
    )?;
    let mut rows = stmt.query([scope.map(Scope::encoded).transpose()?])?;
    let mut records = vec![];
    while let Some(row) = rows.next()? {
        let r: Record = serde_json::from_str(row.get_ref(1)?.as_str()?)?;
        ensure!(
            r.id == row.get::<_, i64>(0)?
                && r.schema == 1
                && r.fingerprint == hash(&r.value)
                && r.value.len() <= 4096
                && records.len() < 1000
                && scope.is_none_or(|s| s == &r.scope),
            "invalid memory data"
        );
        records.push(r)
    }
    Ok(records)
}
impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        ensure!(!path.is_symlink(), "memory symlink denied");
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?
        }
        let db = Connection::open(path)?;
        let app: i64 = db.query_row("PRAGMA application_id", [], |r| r.get(0))?;
        let count: i64 = db.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get(0))?;
        ensure!(
            app == 1095060813 || (app == 0 && count == 0),
            "not a memory database"
        );
        db.execute_batch("BEGIN IMMEDIATE; CREATE TABLE IF NOT EXISTS records(id INTEGER PRIMARY KEY AUTOINCREMENT,scope TEXT NOT NULL,data TEXT NOT NULL); PRAGMA application_id=1095060813; COMMIT;")?;
        Ok(Self(db))
    }
    pub fn save(&mut self, e: Entry) -> Result<Record> {
        let time = now();
        let key = e.key.to_lowercase();
        let scope = e.scope.encoded()?;
        ensure!(
            token(&key)
                && !e.value.trim().is_empty()
                && e.value.len() <= 4096
                && e.expires.is_none_or(|x| x > time),
            "invalid key, content or expiration"
        );
        ensure!(
            (e.kind == Kind::Reference) == e.source.is_some(),
            "invalid source provenance"
        );
        if let Some(s) = &e.source {
            ensure!(
                s.fingerprint == hash(&e.value) && e.scope == Scope::Corpus(s.corpus.clone()),
                "reference requires matching corpus scope"
            )
        }
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let rows = read(&tx, None)?;
        ensure!(rows.len() < 1000, "record limit reached");
        let digest = hash(&e.value);
        let mut version = 1;
        if let Some(id) = e.replaces {
            let mut prev = rows
                .iter()
                .find(|x| x.id == id)
                .context("unknown record")?
                .clone();
            ensure!(
                prev.key == key && prev.scope == e.scope && prev.status != Status::Superseded,
                "replacement scope, key or status mismatch"
            );
            prev.status = Status::Superseded;
            prev.reason = Some("explicit replacement".into());
            prev.modified = time;
            version = prev.version.checked_add(1).context("version overflow")?;
            write(&tx, &prev)?;
        }
        for x in rows.iter().filter(|x| {
            x.scope == e.scope && x.status == Status::Active && x.expires.is_none_or(|t| t > time)
        }) {
            ensure!(
                x.fingerprint != digest || (Some(x.id) == e.replaces && x.source != e.source),
                "duplicate active content"
            );
            ensure!(
                x.key != key || Some(x.id) == e.replaces,
                "conflicting key, explicitly supersede the current id"
            );
        }
        tx.execute("INSERT INTO records(scope,data) VALUES(?1,'')", [scope])?;
        let r = Record {
            id: tx.last_insert_rowid(),
            schema: 1,
            version,
            scope: e.scope,
            key,
            value: e.value,
            fingerprint: digest,
            kind: e.kind,
            status: Status::Active,
            reason: None,
            created: time,
            modified: time,
            expires: e.expires,
            source: e.source,
            admission: "explicit".into(),
            replaces: e.replaces,
        };
        write(&tx, &r)?;
        tx.commit()?;
        Ok(r)
    }
    pub fn forget(&mut self, id: i64) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure!(
            tx.execute("DELETE FROM records WHERE id=?1", [id])? == 1,
            "unknown record"
        );
        tx.commit()?;
        Ok(())
    }
    pub fn expire(&mut self, id: i64) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut r = read(&tx, None)?
            .into_iter()
            .find(|x| x.id == id && x.status == Status::Active)
            .context("unknown active record")?;
        r.modified = now();
        r.expires = Some(r.modified);
        r.status = Status::Expired;
        r.reason = Some("explicit expiration".into());
        write(&tx, &r)?;
        tx.commit()?;
        Ok(())
    }
    pub fn validate(
        &mut self,
        scope: Option<&Scope>,
        index: Option<&Index>,
    ) -> Result<Vec<Record>> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut rows = read(&tx, scope)?;
        let time = now();
        let mut verified = std::collections::HashMap::new();
        for r in rows.iter_mut().filter(|x| x.status == Status::Active) {
            let (status, reason) = if r.expires.is_some_and(|t| t <= time) {
                (Status::Expired, "expiration reached")
            } else if let Some(s) = &r.source {
                let Some(idx) = index.filter(|x| x.manifest.corpus == s.corpus) else {
                    r.status = Status::Unavailable;
                    r.reason = Some("corpus unavailable".into());
                    continue;
                };
                if let Some(ch) = idx.chunks.iter().find(|ch| {
                    ch.id == s.chunk
                        && ch.document == s.document
                        && ch.version == s.version
                        && ch.digest == s.fingerprint
                        && ch.digest == r.fingerprint
                }) {
                    match verified
                        .entry(&ch.document)
                        .or_insert_with(|| idx.check_reference(ch).unwrap_or(Status::Unavailable))
                    {
                        Status::Active => continue,
                        Status::Invalid => (Status::Invalid, "source file deleted"),
                        Status::Stale => (Status::Stale, "source file changed"),
                        _ => {
                            r.status = Status::Unavailable;
                            r.reason = Some("source unavailable".into());
                            continue;
                        }
                    }
                } else if idx.chunks.iter().any(|ch| ch.document == s.document) {
                    (Status::Stale, "indexed source changed")
                } else {
                    (Status::Invalid, "indexed source deleted")
                }
            } else {
                continue;
            };
            r.status = status;
            r.modified = time;
            r.reason = Some(reason.into());
            write(&tx, r)?;
        }
        tx.commit()?;
        Ok(rows)
    }
    pub fn lookup(&mut self, scope: &Scope, index: Option<&Index>, query: &str) -> Result<Lookup> {
        let start = Instant::now();
        ensure!(
            !query.trim().is_empty() && query.len() <= 8192,
            "invalid memory query"
        );
        let q = query.to_lowercase();
        let words = crate::search::terms(&q).collect::<std::collections::BTreeSet<_>>();
        let mut result = Lookup::default();
        let mut rank = vec![];
        for r in self.validate(Some(scope), index)? {
            result.inspected += 1;
            if matches!(
                r.status,
                Status::Invalid | Status::Unavailable | Status::Stale
            ) && let Some(s) = &r.source
            {
                result
                    .blocked
                    .insert((s.document.clone(), s.version.clone()));
            }
            match r.status {
                Status::Active => (),
                Status::Unavailable => {
                    result.unavailable += 1;
                    continue;
                }
                _ => {
                    result.stale += 1;
                    continue;
                }
            }
            let overlap = crate::search::terms(&r.value)
                .collect::<std::collections::BTreeSet<_>>()
                .intersection(&words)
                .count();
            let key = words.contains(&r.key);
            if q == r.key || key || overlap > 0 {
                rank.push(((q == r.key, key, overlap), r))
            }
        }
        rank.sort_by_key(|a| std::cmp::Reverse(a.0));
        if rank.first().is_some_and(|x| x.0.0) {
            rank.truncate(1)
        }
        result.records = rank.into_iter().take(20).map(|x| x.1).collect();
        result.retrieved = result.records.len();
        result.elapsed_ns = start.elapsed().as_nanos();
        Ok(result)
    }
}
