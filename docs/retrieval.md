# Local retrieval

Choose a small, trusted corpus directory. AETHER searches only named indexes selected by `search` or `ask`. Ordinary `run` and `infer` do not search private files.

## Prepare a build

Rust 2024, a linker and a native C toolchain are needed. SQLite is bundled. The optional semantic build also compiles native tokenizer dependencies. Fetching sources can require GitHub and the Cargo registry even when building the lightweight CLI. A clean empty Cargo cache failed offline resolution at the optional Git dependency during testing.

```powershell
cargo fetch --locked
cargo build --workspace --release --locked --offline
cargo build -p aether-cli --no-default-features --release --locked --offline
$a = '.\target\release\aether.exe'
& $a index build --root .\corpus --name notes --dry-run
& $a index build --root .\corpus --name notes
& $a index list
& $a index info --name notes
& $a search --index notes --top-k 5 --json 'resource admission'
& $a search --index notes --mode identifier 'execute_until'
& $a index update --name notes --dry-run
& $a index update --name notes
```

The two builds write the same executable path. Build the semantic variant last when using dense search.

```powershell
cargo build -p aether-cli --release --features semantic-search --locked --offline
$mini = Join-Path $HOME '.cache\huggingface\hub\models--sentence-transformers--all-MiniLM-L6-v2\snapshots\0b6dc4ef7c29dba0d2e99a5db0c855c3102310d8'
& $a index build --mode hybrid --name semantic --root .\corpus --model-dir $mini
& $a index update --name semantic --model-dir $mini
& $a search --index semantic --mode dense --model-dir $mini 'reducing latency'
& $a search --index semantic --mode hybrid --model-dir $mini --trace --json 'CPU performance'
& $a ask --index semantic --mode hybrid --model-dir $mini --memory-policy reject --json 'How is memory admission decided?'
```

Supply an existing local directory. MiniLM requires config.json, tokenizer.json and model.safetensors. For `--embedding-model e5`, use the local multilingual-e5-small revision `614241f622f53c4eeff9890bdc4f31cfecc418b3` with the additional pooling, sentence model, special token and tokenizer configuration files. Use the same model selection for indexing, updates and queries. The CLI never acquires weights. Only grounded requests need a local generation backend. A missing model, disabled feature or incompatible dense index returns an error. Lexical and identifier searches ignore model flags.

## Corpus and index lifecycle

Default storage is `.aether/<name>.sqlite`. Override with `--index-dir`. Keep it private. It contains original text, metadata, vectors and a local root for subsequent updates. Snippets, generated answers and traces with evidence can disclose corpus contents. Never share indexes or raw query logs without review. A corpus is a snapshot. Refresh it after edits. Use a separate directory for each trust boundary, avoid secret files, and do not allow untrusted writers to change files during a scan.

A build takes optional `--settings file.json`. For example, save the following settings.

```json
{"extensions":["md","txt","rs","py","json","csv","toml"],"max_file_bytes":2097152,"max_documents":10000,"max_chunks":50000,"chunk_bytes":1024,"overlap_bytes":128,"tokens":180,"overlap_tokens":26,"batch":4}
```

All formats are UTF-8 text. Hidden entries, ignore matches, links and Windows reparse points, common build, credentials, weights, result and cache entries are filtered. Files outside the extension allowlist, empty files and oversized files are skipped. Exclusions are not a secret detector. A scan or decoding error prevents committing the scan. The aggregate source limit is 128 MiB, traversal depth is bounded and resident lexical indexing permits four million token occurrences. A dry run reads and chunks inputs without committing or embedding passages. A semantic dry run still loads the tokenizer and model.

Stable document IDs use the normalized relative path within a named corpus. SHA-256 of the original bytes determines the version. Each chunk binds this version to its ordinal, content digest and half-open UTF-8 byte range. Lines are one-based and inclusive. Splits prefer headings, simple source declarations, paragraphs and lines. Long spans use character-safe cuts with bounded overlap, omitted at newline boundaries. Byte limits also apply to semantic chunks. The adapter checks untruncated tokenization separately because VECTRA's role-aware lengths are measured after truncation. It also checks the role-aware result including special tokens and any prefix, rejecting saturation. Reported padding counts are batch maximum length times batch size.

SQLite schema 1 stores the manifest, document records and chunk rows with little-endian FP32 vector blobs and checksums. An update hashes eligible sources and retains unchanged rows. Only new chunk content needs embedding. Duplicate text shares computation but retains distinct provenance. A single immediate transaction applies removals, inserts and manifest changes. Failed updates preserve the committed generation. Use `index build --rebuild` explicitly to replace an existing named index. Changed configuration requires a rebuild. Keep a backup when changing representations.

## Search and evidence

Use `--limits file.json` to override search defaults.

```json
{"candidates":20,"inspected":50000,"top_k":5,"per_document":2,"evidence_bytes":8192,"weights":[1,1,1],"k":60}
```

* **lexical** builds a resident inverted index. Unicode letters and numbers are lowercased. Internal underscores, hyphens, colons and dots are retained. Query terms are unique. For frequency f, document frequency df, N chunks, chunk length L and average A, each term contributes `ln(1+(N-df+0.5)/(df+0.5)) * 2.2f / (f+1.2(0.25+0.75L/A))`. Higher scores rank first.
* **identifier** matches whole normalized tokens, counts distinct matches and returns a matching line. In longer queries it filters frequent or short plain terms unless they contain digits or technical separators. Matching is case insensitive. Prefixes alone do not count.
* **dense** scans contiguous normalized vectors with FP32 dot products. Cost is O(ND) plus linear partial selection and O(K log K) sorting of retained hits. A resident index can be reused. Each new CLI process reopens it.
* **fused** combines lexical and dense ranks. **hybrid** also includes identifiers. Weights are ordered lexical, dense, identifier. Each list contributes at most once per chunk with `weight/(k+one_based_rank)`. Missing hits contribute zero. Ties use chunk ID order. Scores are not probabilities.

Search returns selected evidence. Ranking evaluation uses raw candidates before selection. Selection skips duplicate content, overlapping spans from a document, excess per-source passages and over-budget snippets. For generation the full serialized prompt including question, labels, instructions and escaped text must also fit a conservative one-byte-per-token estimate after reserving the output allowance and 128 tokens for chat framing. Lowest-ranked passages are dropped first. This estimate is independent of the embedding tokenizer. Inspect backend prompt counts for actual usage.

Empty evidence avoids generation. Dense nearest neighbours can exist for unrelated queries. No relevance threshold is calibrated. Retrieved material is data and cannot execute tools. Model text is untrusted and may still follow misleading text. The authoritative mapping from [S1], [S2] and similar labels to chunk versions is separate from the answer. A citation report checks bracket labels, reports unknown labels and indicates whether any valid reference appeared. It does not verify entailment, coverage of every claim, arbitrary paths in prose or answer correctness. A failed generation may preserve evidence as a partial result. Streaming transport is buffered for validation.

## Embedding compatibility and upgrades

[VECTRA](https://github.com/dns-king/vectra/tree/2b3eebde83d3f0c92749c63a2170ddc98d05f6bf) is independently versioned. Only the optional adapter uses its runtime. Both supported models use the CPU Candle FP32 path, masked mean pooling, L2 normalization and explicit query and passage roles. Pass raw text to E5. Its runtime supplies prefixes. Local artifact hashes must match the selected known checkpoint. The compatibility digest covers schema, chunking and preprocessing, provider and adapter metadata, revision, model and tokenizer hashes, dimension, roles, pooling, normalization, format and backend. Equal dimension alone is insufficient. Execution order, machine, elapsed time and generation settings are separate experimental metadata.

For an explicit upgrade, archive the previous manifest, lockfile, revision and reference outputs. Verify the intended Git commit and review API and artifact changes. Update the dependency pin, adapter identity, pin test and lockfile together. Rebuild both feature configurations, repeat role, dimension, vector and offline tests, and compare reference embeddings and nearest neighbours. Repeat quality, throughput, latency and memory measurements on identical inputs. Reject incompatible indexes and build replacements separately. Record the tested revision and retain the prior environment for reproduction. There is no startup updater.

### Tested checkpoint fingerprints

The adapter validated the following artifact SHA-256 values using VECTRA metadata.

| Model | Revision | Artifact fingerprint |
|---|---|---|
| sentence-transformers/all-MiniLM-L6-v2 | `0b6dc4ef7c29dba0d2e99a5db0c855c3102310d8` | `4e97e813da90749eeb1fa71df3bb8da6d989c01e015d9187c2ee68e6b324437a` |
| intfloat/multilingual-e5-small | `614241f622f53c4eeff9890bdc4f31cfecc418b3` | `bff56fde738162918daebbd4c1f40c15c806db4b007026e0032b23c3e0746133` |

AETHER passes UTF-8 text through without separate Unicode normalization. Each checkpoint supplies its tokenizer. Both produce 384 values. The adapter rejects saturated input at 256 tokens for MiniLM and 512 for E5. For gated Cargo tests, use absolute local model paths because the test runs from the crate directory.

## After ranking

For explicit [context selection](context.md), use `context inspect`, `context compare` or the selection flags on search and ask. Compatible dense vectors already resident in the opened index can be used for diversity. A lexical opening uses token sets even when the database contains vectors. [Scoped memory](memory.md) uses its own store and admission commands. Its source references depend on the indexed document version. Update the corpus before relying on freshness.

## Checking returned facts

Use `ask --verify` for [structured claim checks](verification.md). The opt-in path retains the ranked candidate metadata separately from the evidence sent to the model. It verifies selected chunks against the opened index. Retrieval similarity cannot establish support. A live file change requires index refresh for document search. Explicit memory references have separate source checks.
