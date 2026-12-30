# Explicit local memory

Persistent memory is off by default. A memory command or an explicit `--memory-scope` opens a separate SQLite database at `.aether/memory/records.sqlite` under the current working directory. Use `--index-dir` to choose the parent directory. The application never saves ordinary conversations, completions, search results or tool output automatically.

Use a private directory. Records are plaintext, and command arguments can enter shell history. Do not supply credentials, configuration secrets or private information you would not want stored. Scope labels filter records within one database. They do not authenticate users. Use separate protected directories for different trust boundaries.

## PowerShell examples

```powershell
$a = '.\target\release\aether.exe'
$saved = & $a memory add --scope project --project demo --kind preference --key language --value Rust | ConvertFrom-Json
& $a memory show $saved.id
& $a memory list --scope project --project demo
& $a memory lookup --scope project --project demo language
$next = & $a memory update $saved.id --scope project --project demo --kind preference --key language --value Julia | ConvertFrom-Json
& $a memory expire $next.id
& $a memory forget $next.id
& $a memory forget $saved.id
```

Use global scope explicitly without an identifier. Project, session and corpus require an identifier via `--scope-id` (alias of `--project`). Session scope is a persistent named namespace. Use `--expires` with Unix seconds to limit retention eligibility. Management commands print JSON. They need no generation or embedding runtime.

- Facts, preferences and notes store an explicitly submitted key and value. Notes use the same scoped key-value structure.
- A result takes an arithmetic expression as its value. The CLI evaluates it with the deterministic arithmetic engine and stores the expression and result after checking the operation budget.
- A reference takes a corpus scope and an indexed chunk ID. The saved content is copied from that chunk. Arbitrary replacement text is rejected.

```powershell
$hit = & $a search --index notes --json 'memory' | ConvertFrom-Json
$chunk = $hit.output.evidence[0].chunk.id
& $a memory add --scope corpus --scope-id notes --kind reference --key policy --chunk $chunk
& $a memory validate --index notes
& $a context inspect --index notes --memory-scope corpus 'policy'
& $a ask --index notes --memory-scope project --project demo --context-policy adaptive --json 'Which language?'
```

Use the reference example when the index contains a matching result. For a query, corpus memory follows the selected index. An explicitly named project or session is independent of the index name.

## Lifecycle and limits

Keys are case-insensitive ASCII names of up to 96 bytes. A database holds at most 1,000 records including inactive versions. Each value is limited to 4,096 UTF-8 bytes. Empty values, duplicate active fingerprints and implicit replacements are rejected. Update (also called supersede) needs an existing ID and the same scope and key. The prior version stays inspectable and the replacement receives a new ID. Writes run in immediate transactions.

Lookup checks expiration, scope, status and provenance. It prioritizes an exact key, then a key token and lexical overlap, with stable ID ordering for ties. Validation compares the indexed version with the original file under the selected corpus root. Missing or inaccessible roots make references unavailable. Run `index update` after file changes. Ordinary document search still reads a snapshot. Changed versions become stale and deleted references invalid when validated against that snapshot. Without a matching opened corpus, validation reports unavailable provenance and excludes the reference. Use an explicit update with the new chunk to refresh it. Forget deletes the specified row only. Superseded versions require separate deletion. There is no secondary search cache. Logical deletion does not guarantee forensic erasure of pages, backups or shell history.

Documents consume their allocation first. At most three eligible memories and 2,048 raw memory bytes can be added, with a separate cap of half the available evidence allowance on the serialized addition. Current document duplicates win. Conflicting explicit `key = value` assignments can trigger abstention. This rule cannot resolve general natural-language contradictions. Memory is untrusted data. Its labels use [M1] and subsequent numbers, separate from [S1] document labels. Ordinary reports omit stored values. Explicit inspection, lookup, generated text and source excerpts may reveal content. Citation labels identify records and do not establish truth.

## Agent access

The [memory agent](agents.md) only performs scoped lookup and reference validation using the existing store. Generated text, extracted claims and successful checks never trigger admission. M labels stay distinct from S labels. Live document verification does not certify an answer on the authority of a preference or other memory alone. Use explicit management commands for any persistent change.
