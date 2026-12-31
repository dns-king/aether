# Runtime architecture

| Component | Responsibility |
|---|---|
| aether-core | Typed configuration, source precedence and validation |
| aether-inference | Backend trait, runtime request and response types, Ollama adapter |
| aether-telemetry | Derived metrics, system inventory, resource sampler |
| aether-policy | Numeric features, training statistics, ridge prediction, frozen artifacts and offline bandit primitives |
| aether-retrieval | Corpus scanning, SQLite snapshots, embedding provider, ranking, evidence and references |
| aether-execution | Task grammar, typed tools, contracts, dependency graphs and traces |
| aether-bench | Workload validation, monitored execution, artifacts, statistics and Markdown |
| aether-cli | PowerShell-friendly commands, diagnostics, exit status and user overrides |

The CLI resolves built-in TOML, optional execution profile, optional file, environment and flags before opening a socket. Unknown file fields and unknown explicit CLI keys fail. The backend validates the configuration again. HTTP origins are parsed as literal loopback socket addresses and compared to their canonical representation. DNS, proxies, redirects, retries and TLS dependencies are unnecessary.

## One request

The synchronous engine manages a single backend and reusable reqwest client. The Ollama adapter drives asynchronous HTTP on a current-thread Tokio runtime. This lets cancellation and timers interrupt a silent socket read without a detached generation thread. An exclusive mutable borrow serializes generation within its runtime. Independent invocations have separate runtimes. Health and inventory use `/api/version` and `/api/tags`. Selection requires an exact installed tag and checks `/api/show` for remote metadata. The adapter translates typed settings to `/api/chat` and returns runtime types. Only the adapter knows the wire format.

The shared measurement path captures a preflight resource snapshot and optionally starts a scoped sampler. The engine checks residency, admits and executes one call, then checks residency again unless interrupted. The caller wakes and joins the sampler. Disabling periodic sampling leaves preflight and request timing enabled. The sampler uses a channel with a timeout so completion wakes it immediately. Per-request aggregates retain endpoints and peaks. Benchmark sample rows are streamed to disk.

The adapter verifies the returned model tag. The manifest records the digest discovered at preflight. An unavailable residency lookup produces `unknown` with an observation error. A different loaded digest for the selected tag produces `conflict` with both digests, even when another tag matches the expected digest. A pre-call conflict blocks generation. A post-call conflict preserves the response as failed evidence and excludes it from scoring and performance statistics. Both stop the benchmark. See [model identity](../benchmarks/README.md#model-identity).

The first resource sample must succeed before a monitored call starts. If a later sample fails, the sampler returns its diagnostic alongside the call outcome. The runner writes the outcome to the independent request stream before stopping. A valid response still contributes timing and correctness data. Partial memory observations remain in the raw record and are excluded from peak summaries.

## Execution limits

An exclusive mutable engine borrow admits one synchronous call with no queue. A pending request can be rejected or interrupted before dispatch. Admitted requests progress through running and optionally streaming to completed, truncated, cancelled, timed out or failed. The adapter checks every streamed model tag and remote marker. A typed callback delivers ordered events inline. A consumer must return promptly. A stalled callback can delay interruption. A broken sink can prevent delivery of the terminal event.

The adapter frames [Ollama NDJSON](https://docs.ollama.com/api/streaming) as bytes before decoding UTF-8. It accepts CRLF, blank lines and a final record at EOF. One record is bounded to 1 MiB and accumulated visible content to 16 MiB. Only assistant content is delivered. Separate thinking is discarded. [Chat metadata](https://docs.ollama.com/api/chat) comes from the terminal record. [In-band errors](https://docs.ollama.com/api/errors), malformed data and premature EOF fail the call. Partial text cannot earn a successful score.

The CLI signals a cancellation handle on Ctrl+C. The adapter races chat I/O with the signal and deadline and checks between records. Returning drops the local generation future. Model discovery and residency are separate HTTP operations with their own timeouts. A dropped connection gives no confirmation of server termination. AETHER never kills the runner. Check the server before starting another experiment after interruption.

The configured timeout also bounds admission plus generation. Session time starts at engine creation and includes work between calls. It covers admission, both residency probes and generation. Expiration during the final probe yields a timeout even when a response arrived. Final bookkeeping can extend elapsed time. By default the plan supplies the call count and sum of requested limits. An explicit session allowance overrides that value. Requests exceeding remaining calls, output tokens, context or the per-call ceiling are rejected unchanged. Dispatch charges a call and reserves the full output limit. A trusted final eval count releases unused tokens. Missing usage keeps the reservation. A reported overrun fails the request and exhausts either an implicit or explicit session token allowance. Reported tokens exclude unknown usage. No local tokenizer enforces exact input size.

Admission compares available physical memory against experimental warning and minimum levels of 2048 and 1024 MiB. Independently it compares sampled process working sets against the runtime target. Observe records findings, warn adds structured diagnostics, and reject also refuses below-minimum or unknown availability and over-budget observed memory. Partial PID matching remains uncertain. Thresholds use `execution.warning_available_memory_mib`, `execution.minimum_available_memory_mib` and `runtime.memory_budget_mib`. This snapshot cannot guarantee headroom during model loading.

## One run

The CLI uses release builds for benchmarks. A plan validates unique IDs, positive task versions and limits, and bounds the run to 10,000 calls including warm-ups. Built-in profiles use embedded JSON. A custom file replaces the task list. The runner fixes model and configuration, assigns UUIDs and uses a unique UTC directory. It writes the planned order and marks the pending sequence before each call. Results are flushed one JSON line at a time. Compact measurement vectors support exact quantiles without retaining generated answers in memory across calls.

Run summaries separate warm-ups, infrastructure outcomes and deterministic checks. Group keys distinguish category, task, output limit and pre-request residency within one model, context, thread and configuration condition. The Markdown report omits raw answers, prompts, error bodies and local output paths. The default output tree is ignored by Git. No background service persists after the CLI exits.

## Task execution

The router receives the original text, the input format and a deterministic-only flag. The benchmark supplies no category, ID, answer or validator. An explicit task file contains a `task` object and optional `contract` and `explain` properties. For example, this exact-key table lookup returns the boolean `false`.

```json
{
  "task": {
    "op": "table",
    "rows": [{"room": 3, "ready": false}, {"room": 30, "ready": true}],
    "key_field": "room",
    "key": 3,
    "value_field": "ready"
  },
  "contract": "boolean"
}
```

The closed registry accepts these shapes. Flat field maps require unique nonempty names and string, number or boolean values. Duplicate keys, nulls and nested values fail. Explicit keys are case-sensitive. Table rows must share column names and unique string or integral keys of one kind.

| Operation | Arguments inside task | Result |
|---|---|---|
| arithmetic | expression | Number |
| statistics | values, metric | Number or summary |
| extract | fields, field | Single scalar |
| select | fields, fields_to_keep | Object with exactly the selected names |
| construct | fields | Object preserving scalar types |
| lookup | entries, key | Exact map value |
| table | rows, key_field, key, value_field | Exact cell |

Contracts are `plain_text`, `integer`, `decimal`, `boolean`, `single_identifier`, `json_object` and `structured_statistics`. An omitted contract is inferred from the operation. Integer answers must be integral JSON numbers. Decimal accepts a JSON number. Identifiers start with an ASCII letter or digit and may also contain underscores or hyphens. Scalar strings retain leading zeros. Structured integer literals must fit signed 64-bit or unsigned 64-bit storage. Larger integers are rejected before JSON conversion. Use strings for larger identifiers. Decimal and exponent notation use binary64. Contract validation checks shape and types. Only the evaluation layer compares against reference answers.

### Supported text patterns

Rules are anchored, with ASCII case folding for commands. Explicit files use the schema directly. Explanation and summarization prefixes request inference. Structured patterns precede numeric parsing. Ambiguous recognized forms can request clarification and invalid operands can be rejected. Other unsupported language falls back to direct inference unless forbidden.

- Start an expression with Calculate, Compute, Evaluate, Find or What is. Use parentheses, unary minus, +, -, *, / or the phrases plus, minus, times, multiplied by and divided by. The phrase `product of A and B` accepts exactly two numeric literals, including negative and decimal values. A trailing period or question mark is optional. An optional second sentence can require “Return only the integer.”
- Use the same verbs with a metric followed by “of” and a numeric JSON array. For example, “Find the sample variance of [2, 4, 6]”. Mean, arithmetic mean and average select the same calculation. Standard deviation defaults to population. A trailing “and explain it” selects hybrid execution. The grammar supports “mean and standard deviation” together.
- Use “Badge ID: A-4. Section: G. Return only the badge ID.” for labelled identifiers. The instruction can also come first, as in “Return the badge ID only. Badge ID: A-4.” Use “Extract pairs from area=North;unit=009” for string pairs. Use `Extract field from {...}`, `Select a,b from {...}`, `Lookup key from {...}` and `Construct JSON {...}` with flat JSON.
- For line lookup use one `Station ID: CODE, SHIFT.` per line, followed by “Return the dispatch code for station ID.” Station IDs compare as whole case-folded identifiers. General narrative archives and mathematical word problems are outside this grammar.

A bare choice question such as “Which one should we pick?” requests clarification without calling a model. Providing options or context takes the question outside this rule.

Plain-text numeric results omit a trailing `.0`. JSON output, numeric strings and structured results retain their existing representations.

Arithmetic compiles to a bounded postfix sequence. The recursive descent parser limits ASCII expressions to 8192 bytes, depth 48 and a 2048-instruction guard. Decimal literals allow up to nine fractional digits. Checked reduced i128 fractions preserve integral results within the signed 64-bit range. Nonintegral results use binary64 division at output, with ordinary floating-point rounding. Division by zero, overflow and unsupported syntax fail.

Statistics use binary64 inputs, a compensated sum and Welford variance centered on the median in sorted order. Empty, non-finite or overflowing series fail. A singleton has zero population variance and undefined sample variation. The full summary uses null for undefined sample values. Requesting one alone fails. Metrics include `count`, `sum`, `minimum`, `maximum`, `mean`, `median`, `population_variance`, `sample_variance`, `population_std_dev`, `sample_std_dev`, `mean_and_std_dev` and `all`.

### Graph and budget semantics

An ordered list of typed input references also defines the dependency edges. Validation checks IDs, signatures, graph budgets and a single reachable sink. Kahn's algorithm uses a FIFO queue, declaration order, ordered adjacency lists and hash-based ID lookup. Expected validation time and storage are O(V + E). Field maps use ordered keys. Median sorting is O(n log n). The executor releases stored values at their last consumer. A failed dependency skips descendants. Fail-fast is the default. Set `graph.continue_independent=true` to let independent branches finish. CLI plans are generated locally from a fixed set of operations.

Defaults allow 32 nodes, 64 edges, depth 8 counting the source, 4096 work units, 65536 input bytes and 1048576 cumulative serialized intermediate bytes. A work unit is an arithmetic instruction, statistical input, field, selected name or table cell. The byte budget includes copies such as verified outputs. Override these with the [graph settings](../configs/default.toml). Invalid plans cannot dispatch inference. Deadlines and cancellation are checked at node boundaries. Synchronous tools run within their size limits and cannot be preempted mid-computation.

Each plan allows zero or one generation. Model initialization is lazy for ordinary tasks. Generation uses the shared engine, resource admission, remaining deadline, token reservation and session controls. Direct mode passes the original text. Hybrid mode sends a compact operation description and computed evidence. For a scalar statistic, the model receives the final value and metric name with a request for one sentence, capped in the prompt at the smaller of 20 words and one third of the token allowance, rounded down with a minimum of one word. This is a length hint. The engine enforces the original token limit and makes no retry. A failed or unavailable explanation can return a partial object with a null explanation and nonzero exit. The model's text remains untrusted. Graph execution buffers the response even with streaming transport. Use `infer --stream` for incremental terminal output.

Traces include IDs, the rule and evidence, decisions, typed dependencies, execution order, statuses, monotonic durations, charged bytes and work units, attempts and reported tokens. Zero calls means zero generated tokens. An attempted call without final usage has unknown tokens. Regular traces exclude raw prompts and intermediate values. The CLI's separate output and local benchmark artifacts can contain sensitive data.

## Retrieval graphs

Explicit `search` and `ask` commands select a named snapshot. Ordinary routing has no implicit access to it. The CLI performs resource admission, prepares the optional provider and opens the index. The retrieval crate owns the provider trait and model compatibility checks. Only its feature-gated adapter imports VECTRA. See [storage and scoring](retrieval.md).

The sequential executor selects the corpus, runs the requested retrievers, fuses multiple ranked lists and selects bounded evidence. Search returns that evidence directly. A grounded graph can instead generate once and validate references. Empty evidence skips generation. Traces distinguish retrieval, embedding and generation work. Citation labels resolve against the evidence that actually fit the prompt.

Graph validation and execution limits still apply. Retrieval also limits inspected chunks, candidates, passages per source and evidence bytes. Cancellation and deadlines are cooperative. A synchronous embedding call or database operation may finish before the next check. Sampled memory admission cannot guarantee a peak ceiling.

### Context and retention

The retrieval crate owns context selection and the separate memory store. The execution graph adds a typed memory lookup and verification branch only for an explicitly selected scope. This branch and the ranked document branch converge at evidence selection. The executor keeps raw memory records in local variables. Only bounded metadata enters the intermediate graph value. The selection step accounts for costs, redundancy, ordering, source verification, final prompt fit and sufficiency before allowing a single grounded generation. Empty or ambiguous selections can bypass generation. Unknown references are reported against the current labels.

Management, inspection and comparison bypass the generation backend. Comparisons rank once per query. The normal graph path retains deadline, cancellation, depth, call and byte checks. Database transactions and the bounded selector run synchronously between cancellation checks. See [context](context.md) and [memory](memory.md).

## Verified execution

[Specialized roles](agents.md) use the same router, graph validator, scheduler, tool implementations and inference session. Verified grounded graphs combine the existing component ranking and fusion into one operation, then select, generate and check. Optional expansion, regeneration and a terminal check are unrolled within eight levels. Only the reasoning role can request generation. The [verifier](verification.md) has no model or filesystem handle.

## Backend selection

RuntimeBackend delegates to Ollama or the optional [native llama.cpp adapter](native-inference.md). Both share the same admission, reservation, deadlines and terminal event logic. Native discovery checks headroom before opening weights. CPU weights live in AETHER. Ollama candidate samples remain external. Deterministic work and search need no generation backend.

## Local application

```text
PowerShell CLI  ────────────────────────────┐
Browser → Axum → bounded queue → worker ────┤
                                            ▼
                                app / execution services
                                   ├─ route → graph → tools
                                   ├─ index → rank → select → verify
                                   ├─ admission → Ollama or native
                                   └─ suite → audit → paired reports
Monitor → sampled system state      Worker → bounded event history
```

The CLI package hosts HTTP-independent application functions in `src/app.rs` and `src/app/service`. Both adapters reuse the graph executor, selector, verification library and suite. The API uses typed tasks and replies. Transport handles loopback and origin checks, session keys, body limits, IDs and a bounded job channel. Every generation runs on one dedicated synchronous worker outside the HTTP Tokio runtime. A separate joined monitor refreshes memory and checks Ollama inventory without loading weights. Model discovery and generation stay on the worker. The browser polls recent events while a job is active and refreshes system status every five seconds while visible.

The application captures candidate IDs from the ranking used for selection. The additional ranking field is excluded from normal CLI trace serialization. The suite remains the authority for sample identities, confidence intervals and dominance. The browser displays those statistics. It never computes a replacement score.
