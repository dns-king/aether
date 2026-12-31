# AETHER

Adaptive Execution and Task Handling Engine for Reasoning

> **AETHER is in active development.** Commands, configuration options and benchmark methods may change.

AETHER runs supported calculations and structured operations locally, and uses Ollama by default for requests that need language generation. An optional [native CPU backend](docs/native-inference.md) runs a compatible local GGUF in process. The Rust 2024 workspace includes an explainable router, bounded sequential execution graphs, resource sampling and reproducible CPU benchmarks. Opt-in [specialized agents](docs/agents.md) coordinate bounded operations and [structured verification](docs/verification.md). They cannot execute arbitrary code.

The optional [frozen policy](docs/policy-learning.md) recommends an evidence selector using the existing lexical ranking. [Held-out tests](docs/policy-evaluation.md) found lower evidence use and lower complete coverage than fixed MMR. Learned selection remains opt-in.

The initial target is Windows 11 x64, an Intel Core i5-12450H (4P + 4E, 12 logical processors) and 16 GB RAM. One request runs at a time. The 8192 MiB working-set target is experimental and advisory by default. Leave room for Windows and other applications.

## Matched experiments

The [benchmark suite](docs/reproducibility.md) pairs results by question and audits saved runs without loading a model. On the original 162 evidence-required questions, the frozen policy covered 54 complete sets and fixed MMR covered 60. [Tracing the losses](docs/evidence-failure-analysis.md) showed that 52 feasible sets eluded every eligible selector. See the [comparison table](docs/results.md#matched-experiments) for retrieval, cost and live generation results.

## Direct vs. selective inference

On 29 December 2026, AETHER ran the same 19 prompts three times with each execution mode using `llama3.2:3b` (Q4_K_M). Direct inference sent every prompt to the model. Selective execution answered 21 requests locally without generation, cutting total wall time by **46.93%** across the 57 pairs.

![Direct versus selective execution. Wall time fell from 250.63 to 133.02 seconds, generated tokens from 2,204 to 1,112 and model calls from 57 to 36. Strict matches rose from 12 to 30 out of 45 scored responses.](docs/charts/selective-inference.png)

Strict matches improved by **40 percentage points**. Twelve responses per mode had no automated check. All three hybrid explanations finished within 64 tokens, but the benchmark did not score their quality.

The workload mix matters. On the 12 original baseline prompts alone, selective execution reduced wall time by **16.64%**. The full comparison added seven prompts, including tasks suited to deterministic tools. See the [paired results](docs/results.md#short-explanations-for-computed-statistics) and [benchmark method](docs/benchmarking.md#selective-inference).

## Earlier baseline measurements

On 27 December 2026, the resident `llama3.2:3b` model completed **36 of 36 baseline requests**. Median client latency was **4.340 s** and aggregate generation throughput was **9.44 tokens/s**. Twelve of 30 checked responses passed the strict output rules. Six responses had no automated check.

AETHER measured a combined working-set peak of **2,659.09 MiB** for itself, Ollama and the runner. An independent Windows sampler measured **2,663.80 MiB**. These figures describe one release run of 12 tasks, each repeated three times. See the [validated results](docs/results.md) for the smoke run, scoring breakdown, memory checks and limits on comparison.

A [follow-up run](docs/results.md#follow-up-validation) completed all 36 measured calls at 7.96 tokens/s aggregate generation and 4.819 s median latency. Available system memory fell to 422 MiB. Check system headroom as well as the process budget before benchmarking.

## Streaming, threads and output limits

These measurements come from an earlier experimental build using `llama3.2:3b` (Q4_K_M) on the same CPU. The three experiments covered 114 measured calls, with warm-ups excluded. [Full results and methodology](docs/results.md#controlled-local-comparisons) include the workload mix, execution order and independent Windows memory checks.

![Median time to first visible text was 0.197 seconds. Median wall time was 4.869 seconds with streaming and 4.212 seconds without it.](docs/charts/streaming.png)

Streaming delivered the first visible text in **197 ms at the median**. The longest wait was 10.319 s on a ledger lookup. All 12 pairs produced identical text, and total latency varied with execution order.

![Generation rates ranged from 7.48 to 9.18 tokens per second across six requested thread configurations. The chart shows the minimum and maximum round rates for each.](docs/charts/threads.png)

Eight requested threads had the highest aggregate generation rate. The leader changed each round, from eight threads to four to the backend default. Three rounds leave the ranking open.

![At output limits of 64, 128 and 256 tokens, length stops fell from six to three to zero. Strict passes stayed at three out of twelve, and mean latency rose from 4.660 to 8.644 seconds.](docs/charts/output-budget.png)

At 256 tokens, every response finished without a length stop. **Strict passes stayed at 3 of 12** at every limit. Extra explanations and Markdown still broke exact-output checks.

## Build and run

Use stable Rust with Cargo and a working native linker (on Windows, Visual Studio C++ Build Tools and Windows SDK). Run from this directory in PowerShell. The first build can require network access for crates.

```powershell
cargo fetch --locked
cargo build --release --workspace --locked --offline
$a = '.\target\release\aether.exe'
& $a --help
& $a config show
& $a models list
& $a doctor
```

The default backend needs a running Ollama server with local weights for model commands and inference. Select an exact tag from the list. An empty list means inference is unavailable. AETHER never pulls a model or starts a service. The following examples assume the historical tag is installed.

```powershell
$model = 'llama3.2:3b'
& $a doctor --model $model
if ($LASTEXITCODE) { throw 'Check Ollama and the selected local tag' }
& $a infer --model $model --json 'Explain cosine similarity.'
if ($LASTEXITCODE) { throw 'Inference failed' }
& $a bench --model $model --profile smoke
if ($LASTEXITCODE) { throw 'Inspect the smoke failure before continuing' }
& $a bench --model $model --profile baseline
```

Ordinary inference writes text to stdout and metrics to stderr. JSON combines settings, backend details and the request record. The benchmark prints its plan to stderr and the successful run directory to stdout. A failed request gives a nonzero exit even with continuation enabled. Inspect the directory printed in the plan.

## Run a local GGUF

After [preparing the native toolchain](docs/native-inference.md), select a trusted Llama 3 Instruct GGUF. No server is required for native generation. See [CPU scheduling](docs/cpu-scheduling.md) for separate prefill and generation threads, measurements and cache controls.

```powershell
cargo build -p aether-cli --features native-llama --locked --release --offline
$env:AETHER_NATIVE_MODEL_PATH = (Resolve-Path '.\models\instruct.gguf').Path
& $a model inspect
& $a infer --backend native --stream 'Explain attention.'
& $a bench --experiment native-context --dry-run
```

## Search local documents

Build a named index from a trusted directory. BM25 and exact identifiers work without Ollama or embedding weights. Only `ask` sends selected excerpts to local generation.

```powershell
& $a index build --root .\docs --name manuals
& $a search --index manuals --mode lexical 'memory admission'
& $a ask --index manuals --mode lexical 'How does memory admission work?'
& $a index update --name manuals
```

For dense and hybrid search, build with `--features semantic-search` and supply a local model directory. The optional adapter pins a revision of the independent VECTRA project. Cargo may need network access for source dependencies on first setup. See the [retrieval guide](docs/retrieval.md) for offline preparation, index privacy and citation limits, and the [local measurements](docs/results.md#local-retrieval) for quality and cost.

## Control evidence and memory

Inspect how passages compete for prompt space without calling Ollama. With a named index, use the [context guide](docs/context.md) to compare selection policies or change the grounded prompt.

```powershell
& $a context compare --index manuals 'memory admission'
& $a ask --index manuals --context-policy top-k --top-k 1 'How does memory admission work?'
```

The original selection and prompt remain the defaults. [Local memory](docs/memory.md) is optional and disabled by default. Only explicit saves create records. Keep the database private. See [experimental methods](docs/benchmarking.md#context-and-memory-studies) and [measurements](docs/results.md#context-selection-and-grounded-answers).

## Verify a candidate

Inspect agent capabilities, check a calculation or verify a supplied answer and evidence offline. These examples require no inference server or model weights.

```powershell
$a = '.\target\release\aether.exe'
& $a agents list
& $a run --verified 'Calculate (32 * 12) - 36'
& $a verify --input fixtures/verification/example.json --json
```

For an existing index, add `--verify` to `ask`. A valid source label can still accompany a wrong answer. The verifier checks a small assertion grammar and can abstain. See [measurements and limitations](docs/results.md#structured-verification).

## Route and run a task

After building, try these commands even with Ollama stopped.

```powershell
& $a route 'Compute the median of [4, 8, 12]'
& $a plan 'Calculate the mean of [1, 2, 3] and explain it'
& $a run --deterministic-only 'Calculate (25 + 5) / 3'
& $a run --json --trace 'Calculate 17 * 4'
& $a run --input fixtures/tasks/example.json
& $a run --deterministic-only 'Extract pairs from rack=N4;item=007'
& $a bench --experiment routing
& $a bench --experiment overhead
& $a bench --experiment selective-inference --dry-run
```

`route` reports the rule and policy. `plan` also validates the graph. Neither executes it. `run` executes a supported request, asks for clarification through a diagnostic, rejects invalid input or calls the model. Use `--deterministic-only` to forbid fallback. Free-form word problems, explanations and code-writing requests generally need inference. Use `infer` to bypass routing.

For a hybrid request, `run` computes the result first and asks the model to explain the evidence. The model cannot replace the result. Check the exit code before consuming partial output. With `--trace`, diagnostics go to stderr unless `--json` is also set. The trace omits prompt and result values. See [grammar and limits](docs/architecture.md#task-execution) and [comparison methods](docs/benchmarking.md#selective-inference).

## Streaming and execution limits

```powershell
& $a infer --stream --threads 4 --max-tokens 128 --deadline-seconds 30 'Explain attention.'
& $a infer --execution-profile interactive --jsonl 'Explain cosine similarity.'
& $a bench --profile smoke --stream --memory-policy reject
& $a bench --experiment streaming --dry-run
& $a bench --experiment threads --dry-run
& $a bench --experiment output-budget --dry-run
```

Remove `--dry-run` to execute one plan. Streaming writes flushed answer fragments to stdout. Use `--stream --jsonl` for ordered events with a terminal state and timing information. Concatenate only `content_delta.content` values. Check the exit code and terminal state before using an answer. Ctrl+C interrupts the client. Output already displayed can be incomplete. Keep `--json` for non-streaming inference.

Experimental execution profiles apply to single inference and configuration inspection. Each enables streaming and allows one call. Benchmark profiles remain separate.

| Execution profile | Context | Output ceiling | Request seconds |
|---|---:|---:|---:|
| interactive | 2048 | 128 | 60 |
| balanced | 2048 | 256 | 120 |
| extended | 4096 | 512 | 180 |

Use `--max-calls`, `--session-tokens` and `--session-seconds` to bound a session including warm-ups. The default admission policy observes memory. Choose `--memory-policy warn` or `reject` for diagnostics or enforcement. See [execution semantics](docs/architecture.md#execution-limits) and [controlled comparisons](docs/benchmarking.md#controlled-comparisons).

## Settings

[Built-in defaults](configs/default.toml) are compiled in. A selected execution profile overlays these defaults before all other overrides. Pass a partial TOML file with `--config`. Each field accepts an environment override named `AETHER_SECTION_FIELD`, then a CLI override. Use `--set section.field=value` for fields without a dedicated flag. Unset thread count and keep-alive delegate to Ollama. Smoke uses one measured repetition unless explicitly overridden, including by a file. `config show` displays general defaults. Check the benchmark plan for the actual profile counts and budget.

```powershell
& $a config show --config configs/benchmark.toml --threads 4
& $a infer --context 2048 --max-tokens 64 --threads 4 'Explain embeddings.'
& $a bench --workload fixtures/workloads/baseline.json --runs 1 --warmups 1 --output benchmarks/results
```

The deterministic path requires only the binary. Built-in fixtures work offline. No Python, Docker, external inference service, administrator or GPU is required. The client accepts canonical HTTP loopback IPs with a port, disables proxies and redirects, rejects remote model indicators and requests zero GPU layers. Use a trusted local server with local-only weights. The client cannot attest to server internals or independently prove device use.

## Validation and interpretation

```powershell
cargo fmt --all -- --check
cargo check --workspace --all-targets
cargo test --workspace --offline
cargo test --workspace --release --offline
cargo clippy --workspace --all-targets -- -D warnings
```

Tests use ephemeral local servers. Release tests also exercise the complete CLI profiles and interruption. To opt into one real chat in a fresh PowerShell session with the selected model available, run

```powershell
$env:AETHER_REAL = '1'
$env:AETHER_INFERENCE_MODEL = 'llama3.2:3b'
try { cargo test --release -p aether-cli --test local real_local_chat -- --ignored --exact }
finally { Remove-Item Env:AETHER_REAL, Env:AETHER_INFERENCE_MODEL }
```

Start with `summary.json` and inspect raw records for failures, residency, token counts and sample coverage. Generated text, custom prompts, paths and backend errors are private local data. Review before sharing. A successful request can still give a wrong answer. Only streaming measurements provide a first-visible-content proxy.

See [architecture](docs/architecture.md), [experimental methodology](docs/benchmarking.md) and the [artifact guide](benchmarks/README.md).

## License

AETHER is licensed under the [Apache License, Version 2.0](LICENSE) (`Apache-2.0`). Ollama and any models you use with AETHER have their own licenses.
