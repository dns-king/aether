# AETHER

**Adaptive Execution and Task Handling Engine for Reasoning** is a local Rust runtime for deciding when a task needs a language model. Inspect a route, follow the execution graph and measure the cost of the result on a CPU.

**Active development** · [Download v0.1.0 for Windows x64](https://github.com/dns-king/aether/releases/tag/v0.1.0) · [Apache 2.0](LICENSE) · [Local API](docs/api.md) · [Results](docs/results.md)

![AETHER running the embedded dashboard on Windows with the configured inference endpoint unavailable](docs/images/overview.png)

## What you can do

- Calculate and validate supported expressions, statistics and structured operations without a model.
- Plan a graph before generation. Inspect dependencies, actual tool calls, budgets and timing.
- Rank local documents, inspect context selection and check structured claims against cited passages.
- Compare saved experiments with paired statistics, evidence loss diagnostics and independent journal audits.

## Selected measurements

| Workload | Baseline | Comparison | What changed |
|---|---|---|---|
| 19 mixed native prompts | Direct 114.17 s | Selective 75.10 s | Seven calls avoided. Strict checks passed on 5 vs 10 of 15. |
| Nine native prompts twice | No reuse 38.30 s | Prefix reuse 20.39 s | 18/18 output pairs matched. Both passed 12/18. |
| 108 labelled retrieval questions | BM25 MRR@10 .7643 | Hybrid .8653 | Higher rank quality cost more CPU time. |
| 162 evidence-required questions | MMR 60 complete | Learned 54 complete | The frozen selector remains opt-in. |

These studies ran on an Intel Core i5-12450H with 16 GB RAM. See [ablation studies](docs/ablation-studies.md) for uncertainty and [earlier measurements](docs/cli.md) for the separate three-pass Ollama study. The [benchmark protocol](docs/experimental-methodology.md) defines pairing and denominators.

## Quick start

From a Windows x64 package, run `.\aether.exe serve`. From source, use stable Rust, the MSVC C++ build tools and Windows SDK. Fetch dependencies once while online.

```powershell
cargo fetch --locked
cargo build -p aether-cli --release --locked --offline
$a = '.\target\release\aether.exe'
& $a serve
```

Open the printed loopback address. In **Playground**, run `Calculate (25 + 5) / 3` and inspect the three graph nodes. In **Retrieval**, inspect the example index. In **Verification**, check the prefilled claim. In **Benchmarks**, inspect the public smoke snapshot. No weights, external server or internet connection are required. [Walkthrough](docs/quickstart.md) · [Dashboard guide](docs/dashboard.md)

## Architecture

The CLI and HTTP transport call synchronous Rust services. A single bounded worker keeps inference separate from HTTP handling. Ollama is the default generation backend. The optional native adapter runs a compatible local GGUF. Optional dense search uses a pinned VECTRA revision. See the [architecture diagram](docs/architecture.md).

```powershell
& $a route 'Compute the median of [4, 8, 12]' --json
& $a plan 'Calculate the mean of [1, 2, 3] and explain it' --json
& $a run 'Calculate (25 + 5) / 3' --deterministic-only --trace --json
& $a suite run --profile smoke
```

With the server running in a separate terminal, check the API.

```powershell
$api = 'http://127.0.0.1:8181/api/v1'
$s = Invoke-RestMethod "$api/session" -Method Post -Headers @{'X-Aether'='local'}
Invoke-RestMethod "$api/health" -Headers @{Authorization="Bearer $($s.token)"}
```

## Limits and guides

This is a single-user local tool. The server admits one active generation at a time. The 8192 MiB memory target is advisory by default. Model availability, hardware, prompt formats and runtime scheduling affect performance. The historical 18-question QA pilot yielded only 1/12 strict factual passes for both MMR and learned selection. No generated response achieved verified cited support. Backend timings are confounded by prompt processing and order.

- [API and examples](docs/api.md) · [Security](docs/security.md) · [Troubleshooting](docs/troubleshooting.md)
- [CLI reference](docs/cli.md) · [Native inference](docs/native-inference.md) · [Retrieval](docs/retrieval.md) · [Context](docs/context.md) · [Memory](docs/memory.md)
- [Agents](docs/agents.md) · [Verification](docs/verification.md) · [Policy evaluation](docs/policy-evaluation.md) · [Evidence loss](docs/evidence-failure-analysis.md)
- [Benchmarking](docs/benchmarking.md) · [Reproduction](docs/reproducibility.md) · [Release guide](docs/release.md) · [Changelog](CHANGELOG.md)

## License

[Apache License 2.0](LICENSE). Model weights and external runtimes have their own licenses.
