# AETHER

Adaptive Execution and Task Handling Engine for Reasoning

> **AETHER is in active development.** Commands, configuration options and benchmark methods may change.

AETHER measures the cost of direct, non-streaming local Ollama inference before introducing agent orchestration. This Rust 2024 workspace provides an inference CLI, resource sampling and reproducible single-model benchmarks. It has no agents, repository access or code execution.

The initial target is Windows 11 x64, an Intel Core i5-12450H (4P + 4E, 12 logical processors) and 16 GB RAM. One request runs at a time. The 8192 MiB working-set target is experimental and advisory. Leave room for Windows and other applications.

## Measured on the target laptop

On 27 December 2026, the resident `llama3.2:3b` model completed **36 of 36 baseline requests**. Median client latency was **4.340 s** and aggregate generation throughput was **9.44 tokens/s**. Twelve of 30 checked responses passed the strict output rules. Six responses had no automated check.

AETHER measured a combined working-set peak of **2,659.09 MiB** for itself, Ollama and the runner. An independent Windows sampler measured **2,663.80 MiB**. These figures describe one release run of 12 tasks, each repeated three times. See the [validated results](docs/results.md) for the smoke run, scoring breakdown, memory checks and limits on comparison.

A [follow-up run](docs/results.md#follow-up-validation) completed all 36 measured calls at 7.96 tokens/s aggregate generation and 4.819 s median latency. Available system memory fell to 422 MiB. Check system headroom as well as the process budget before benchmarking.

## Benchmark comparisons

These measurements come from an **unpublished experimental build** using `llama3.2:3b` (Q4_K_M) on the same CPU. The three experiments covered 114 measured calls, with warm-ups excluded. [Full results and methodology](docs/results.md#controlled-local-comparisons) include the workload mix, execution order and independent Windows memory checks.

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

Use an existing Ollama server with local weights. Select an exact tag from the list. An empty list means inference is unavailable. AETHER never pulls a model or starts a service. The following examples assume the historical tag is installed.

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

## Settings

[Built-in defaults](configs/default.toml) are compiled in. Pass a partial TOML file with `--config`. Each field accepts an environment override named `AETHER_SECTION_FIELD`, then a CLI override. Use `--set section.field=value` for fields without a dedicated flag. Unset thread count and keep-alive delegate to Ollama. Smoke uses one measured repetition unless explicitly overridden, including by a file. `config show` displays general defaults. Check the benchmark plan for the actual profile counts and budget.

```powershell
& $a config show --config configs/benchmark.toml --threads 4
& $a infer --context 2048 --max-tokens 64 --threads 4 'Explain embeddings.'
& $a bench --workload fixtures/workloads/baseline.json --runs 1 --warmups 1 --output benchmarks/results
```

The runtime requires only the binary and local Ollama. Built-in fixtures work offline. No Python, Docker, external inference service, administrator or GPU is required. The client accepts canonical HTTP loopback IPs with a port, disables proxies and redirects, rejects remote model indicators and requests zero GPU layers. Use a trusted local server with local-only weights. The client cannot attest to server internals or independently prove device use.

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

Read `summary.md` first, then inspect raw records for failures, residency, token counts and sample coverage. Generated text, custom prompts, paths and backend errors are private local data. Review before sharing. A successful request can still give a wrong answer. Timings exclude discovery and resource setup. No first-token latency is available.

See [architecture](docs/architecture.md), [experimental methodology](docs/benchmarking.md) and the [artifact guide](benchmarks/README.md).

## License

AETHER is licensed under the [Apache License, Version 2.0](LICENSE) (`Apache-2.0`). Ollama and any models you use with AETHER have their own licenses.
