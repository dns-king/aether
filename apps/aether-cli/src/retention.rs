use super::*;
use aether_retrieval::memory::Kind;
use aether_retrieval::{Index, memory::*};
#[derive(clap::Args)]
pub struct ScopeArgs {
    #[arg(long)]
    scope: String,
    #[arg(long, visible_alias = "scope-id")]
    project: Option<String>,
}
impl ScopeArgs {
    fn parse(&self) -> Result<Scope> {
        Scope::parse(&self.scope, self.project.as_deref())
    }
}
#[derive(clap::Args)]
pub struct Save {
    #[command(flatten)]
    scope: ScopeArgs,
    #[arg(long)]
    key: String,
    #[arg(long)]
    value: Option<String>,
    #[arg(long,default_value="fact",value_parser=["fact","note","preference","reference","result"])]
    kind: String,
    #[arg(long)]
    chunk: Option<String>,
    /// Unix seconds
    #[arg(long)]
    expires: Option<u64>,
}
#[derive(Subcommand)]
pub enum Command {
    Add(Save),
    #[command(visible_alias = "supersede")]
    Update {
        id: i64,
        #[command(flatten)]
        save: Save,
    },
    List(ScopeArgs),
    Lookup {
        #[command(flatten)]
        scope: ScopeArgs,
        query: String,
    },
    Show {
        id: i64,
    },
    Forget {
        id: i64,
    },
    Expire {
        id: i64,
    },
    Validate {
        #[arg(long)]
        index: Option<String>,
    },
}
pub fn manage(cmd: &Command, local: &retrieve::Local, c: &Config) -> Result<()> {
    retrieve::guarded(c, || {
        let open = |s: &Scope| -> Result<Option<Index>> {
            if let Scope::Corpus(name) = s {
                let path = local.path(name)?;
                if path.exists() {
                    let idx = Index::open(&path, None)?;
                    ensure!(&idx.manifest.corpus == name, "corpus mismatch");
                    return Ok(Some(idx));
                }
            }
            Ok(None)
        };
        let mut db = Store::open(&local.dir.join("memory/records.sqlite"))?;
        let body = match cmd {
            Command::Add(save) | Command::Update { save, .. } => {
                let scope = save.scope.parse()?;
                let kind: Kind = serde_json::from_value(json!(save.kind))?;
                let mut source = None;
                let value = if kind == Kind::Reference {
                    ensure!(save.value.is_none(), "reference uses indexed text");
                    let idx = open(&scope)?.context("use an available corpus scope")?;
                    let ch = idx
                        .chunks
                        .iter()
                        .find(|x| Some(&x.id) == save.chunk.as_ref())
                        .context("provide a current chunk id")?;
                    ensure!(
                        idx.check_reference(ch)? == Status::Active,
                        "source changed, update index first"
                    );
                    source = Some(Reference::new(&idx, ch));
                    ch.text.clone()
                } else {
                    ensure!(save.chunk.is_none(), "chunk requires reference");
                    let v = save.value.as_ref().context("missing value")?;
                    if kind == Kind::Result {
                        let expr = aether_execution::arithmetic::Expression::parse(v)?;
                        ensure!(expr.cost() <= c.graph.max_operations, "operation budget");
                        format!("{} = {}", v, expr.evaluate()?)
                    } else {
                        v.clone()
                    }
                };
                let replaces = if let Command::Update { id, .. } = cmd {
                    Some(*id)
                } else {
                    None
                };
                let r = db.save(Entry {
                    key: save.key.clone(),
                    scope,
                    value,
                    kind,
                    expires: save.expires,
                    source,
                    replaces,
                })?;
                json!({"admitted":1,"id":r.id,"version":r.version,"fingerprint":r.fingerprint})
            }
            Command::Forget { id } => {
                db.forget(*id)?;
                json!({"forgotten":id})
            }
            Command::Expire { id } => {
                db.expire(*id)?;
                json!({"expired":id})
            }
            Command::Show { id } => {
                let row = db
                    .validate(None, None)?
                    .into_iter()
                    .find(|x| x.id == *id)
                    .context("unknown record")?;
                json!(
                    db.validate(Some(&row.scope), open(&row.scope)?.as_ref())?
                        .into_iter()
                        .find(|x| x.id == *id)
                        .context("record changed")?
                )
            }
            Command::Lookup { scope, query } => {
                let s = scope.parse()?;
                let v = db.lookup(&s, open(&s)?.as_ref(), query)?;
                json!({"stats":v,"records":v.records()})
            }
            Command::List(scope) => {
                let s = scope.parse()?;
                json!(db.validate(Some(&s), open(&s)?.as_ref())?)
            }
            Command::Validate { index } => {
                let idx = index
                    .as_ref()
                    .map(|n| open(&Scope::Corpus(n.clone())))
                    .transpose()?
                    .flatten();
                let rows = db.validate(None, idx.as_ref())?;
                json!(
                    rows.iter()
                        .map(|r| json!({"id":r.id,"status":r.status,"reason":r.reason}))
                        .collect::<Vec<_>>()
                )
            }
        };
        println!("{body}");
        Ok(())
    })
}
