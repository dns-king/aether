# Runtime architecture

| Component | Responsibility |
|---|---|
| aether-core | Typed configuration, source precedence and validation |
| aether-inference | Backend trait, runtime request and response types, Ollama adapter |
| aether-telemetry | Derived metrics, system inventory, resource sampler |
| aether-bench | Workload validation, monitored execution, artifacts, statistics and Markdown |
| aether-cli | PowerShell-friendly commands, diagnostics, exit status and user overrides |

The CLI resolves built-in TOML, optional file, environment and flags before opening a socket. Unknown file fields and unknown explicit CLI keys fail. The backend validates the configuration again. HTTP origins are parsed as literal loopback socket addresses and compared to their canonical representation. DNS, proxies, redirects, retries and TLS dependencies are unnecessary.

## One request

The synchronous backend uses a single blocking reqwest client. An exclusive mutable borrow serializes generation within its runtime. Independent invocations have separate runtimes. Health and inventory use `/api/version` and `/api/tags`. Selection requires an exact installed tag and checks `/api/show` for remote metadata. The adapter translates typed settings to `/api/chat` and returns runtime types. Only the adapter knows the wire format.

The shared measurement path snapshots `/api/ps`, captures an initial resource sample, starts a scoped sampling thread, calls generate, wakes and joins the sampler, then checks residency again. Disabling resource sampling leaves request timing enabled. The sampler uses a channel with a timeout so completion wakes it immediately. Per-request aggregates retain endpoints and peaks. Benchmark sample rows are streamed to disk.

The adapter verifies the returned model tag. The manifest records the digest discovered at preflight. An unavailable residency lookup produces `unknown` with an observation error. A different loaded digest for the selected tag produces `conflict` with both digests, even when another tag matches the expected digest. A pre-call conflict blocks generation. A post-call conflict preserves the response as failed evidence and excludes it from scoring and performance statistics. Both stop the benchmark. See [model identity](../benchmarks/README.md#model-identity).

The first resource sample must succeed before a monitored call starts. If a later sample fails, the sampler returns its diagnostic alongside the call outcome. The runner writes the outcome to the independent request stream before stopping. A valid response still contributes timing and correctness data. Partial memory observations remain in the raw record and are excluded from peak summaries.

## One run

The CLI uses release builds for benchmarks. A plan validates unique IDs, positive task versions and limits, and bounds the run to 10,000 calls including warm-ups. Built-in profiles use embedded JSON. A custom file replaces the task list. The runner fixes model and configuration, assigns UUIDs and uses a unique UTC directory. It writes the planned order and marks the pending sequence before each call. Results are flushed one JSON line at a time. Compact measurement vectors support exact quantiles without retaining generated answers in memory across calls.

Run summaries separate warm-ups, infrastructure outcomes and deterministic checks. Group keys distinguish category, task, output limit and pre-request residency within one model, context, thread and configuration condition. The Markdown report omits raw answers, prompts, error bodies and local output paths. The default output tree is ignored by Git. No background service persists after the CLI exits.
