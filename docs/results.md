# Local inference on the i5-12450H

On 27 December 2026 UTC, AETHER completed all **36 measured baseline requests** with the model resident. It generated **1,119 tokens in 118.558 seconds of backend generation time**, or **9.44 tokens/s**. Across the full 148.625 seconds of client request time, the same output averaged **7.53 tokens/s**. The complete benchmark took 159.99 seconds including warm-up, sampling setup, residency checks and reporting.

These are the runs after correcting attribution of Ollama's Windows runner. The earlier sampler missed `llama-server.exe`. Use the corrected runs for memory comparisons. Both runs used the same model and settings as their respective predecessors. Background load and sampling differed, so the timing differences cannot establish a speedup.

## Test conditions

| Setting | Recorded value |
|---|---|
| Hardware | Intel Core i5-12450H, 8 physical cores, 12 logical processors, 16 GB installed RAM |
| Software | Windows 11 Home, AETHER 0.1.0 release, rustc 1.100.0, Ollama 0.40.25 |
| Model | `llama3.2:3b`, 3.2B parameters, Q4_K_M |
| Model digest | `a80c4f17acd55265feec403c7aef86be0c25983ab279d83f3bcd3abbcb5b8b72` |
| Execution | One request at a time, `num_gpu=0`, backend-selected CPU threads, non-streaming chat |
| Generation | Context 2048, temperature 0, seed 42, task limits of 64 or 128 tokens |
| Order | One warm-up per profile, then seeded cyclic rotations of the [fixtures](../fixtures/workloads/baseline.json) |

Ollama reported 100% CPU in its process listing. Every measured post-request snapshot reported zero VRAM. These are backend observations. The experiment did not independently trace device execution.

## Results by profile

The table excludes warm-ups except in the elapsed-time row. The latency distribution describes each profile's specific mix of requests. Smoke uses only three short tasks. The baseline repeats 12 tasks three times each.

| Measurement | Smoke | Baseline |
|---|---:|---:|
| Successful calls / measured calls | 3 / 3 | 36 / 36 |
| Passed / deterministically checked | 2 / 3 | 12 / 30 |
| Reported prompt evaluation tokens | 129 | 7,218 |
| Generated tokens | 72 | 1,119 |
| Total client request time | 8.161 s | 148.625 s |
| Elapsed time including warm-up | 16.21 s | 159.99 s |
| Mean client latency | 2.720 s | 4.128 s |
| Median client latency | 0.739 s | 4.340 s |
| Client latency range | 0.567–6.855 s | 0.346–13.702 s |
| Mean of per-request generation rates | 11.97 tokens/s | 10.69 tokens/s |
| Aggregate generation rate | 9.81 tokens/s | 9.44 tokens/s |
| Generated tokens / total client request time | 8.82 tokens/s | 7.53 tokens/s |
| Minimum sampled available system memory | 2,226.67 MiB | 1,876.71 MiB |

The aggregate rate divides the total generated tokens by the total generation duration. Short answers receive the same weight as long answers only in the per-request mean. Repeated prompts may benefit from cached context. Prompt evaluation counts cannot establish full logical input length or uncached processing speed. Three observations per task give little evidence about tail latency.

An earlier separate request started with the model reported unloaded. It took 20.920 s, including 4.287 s of backend loading, and hit its 128-token limit. This single observation is excluded from both profiles. It cannot establish typical cold-start latency.

## What passed the answer checks

| Baseline tasks | Measured answers | Outcome |
|---|---:|---|
| Ticket extraction, routing, capital, logical ordering | 12 | All passed their exact checks |
| Arithmetic, JSON record, both ledger lookups | 12 | Expected information appeared with extra prose, repeated values or Markdown. All failed the strict format rules. |
| Boxes and inventory | 6 | All stopped at the 64-token limit and failed validation |
| Code generation and summarization | 6 | No automatic check. Generated code was never executed. |

The strict pass rate was **40% of 30 checked answers**. A completed HTTP generation can still be truncated or fail its answer check. The observations above preserve the original scores. They do not establish general model accuracy.

## Independent Windows check

Windows CIM identified the Ollama server and its direct runner by installation location, creation time and parent PID before and after each run. A separate PowerShell process read `WorkingSet64` with a requested 150 ms wait. AETHER sampled through sysinfo with a requested 250 ms wait. Each sampler summed simultaneous working sets for AETHER, the server and the runner before taking the peak over measured request windows.

| Sampled peak | AETHER | Windows | Absolute difference |
|---|---:|---:|---:|
| Smoke runner | 2,246.012 MiB | 2,246.004 MiB | 0.008 MiB |
| Smoke combined | 2,313.984 MiB | 2,313.977 MiB | 0.008 MiB |
| Baseline runner | 2,590.434 MiB | 2,595.113 MiB | 4.680 MiB |
| Baseline combined | 2,659.090 MiB | 2,663.801 MiB | 4.711 MiB |

Differences use unrounded values. The baseline combined peaks differed by **0.18%** relative to Windows. All 30 smoke and 519 baseline AETHER observations had a Windows sample within 98 ms. Median absolute paired differences were zero for the combined working sets. The largest individual baseline difference was 88.47 MiB during a change in runner memory. Near agreement on peaks does not guarantee identical instantaneous readings.

The sampled sums stayed below the advisory 8,192 MiB budget. Shared pages may count twice, and samples can miss spikes. One server and one runner were observed. Attribution to a single client is uncertain with concurrent sessions. The limit is advisory and does not reserve physical memory.

## Evidence and reproduction

| Corrected run | UTC start | Run ID |
|---|---|---|
| Smoke | 2026-12-27 15:23:41 | `984c76c4-bed8-4f41-be0e-5f8da53f080a` |
| Baseline | 2026-12-27 15:24:04 | `eaf7e552-b347-4326-ad30-a9f8ae7c0727` |

The [artifact guide](../benchmarks/README.md) explains how to locate local records by run ID. Raw outputs remain private and excluded from Git. The independent audit recomputed request counts, answers, ordering, timing, throughput, memory peaks and all 27 summary groups. The manifests record a dirty checkout and no commit ID. Input fingerprints identify the configuration and fixtures, but the exact source revision cannot be recovered from those hashes.

To repeat the resident condition, use the [release build instructions](../README.md#build-and-run), verify the model digest, run the gated real-chat test once, then run smoke and baseline without changing settings. Confirm residency before comparing samples. Record power state and background activity alongside future runs. See [measurement definitions and the optional historical procedure](benchmarking.md). No controlled comparison with the Python workflow was performed.

## Follow-up validation

After the digest and resource-write fixes, a separate release run on the same laptop used the same model digest, configuration, workload fingerprints, order and generation budgets. All residency snapshots reported the model resident. No digest conflicts or sampling errors occurred. Each profile excluded one warm-up.

| Measurement | Smoke | Baseline |
|---|---:|---:|
| Successful calls / measured calls | 3 / 3 | 36 / 36 |
| Passed / deterministically checked | 2 / 3 | 12 / 30 |
| Median client latency | 0.818 s | 4.819 s |
| Aggregate generation rate | 8.50 tokens/s | 7.96 tokens/s |
| AETHER combined sampled peak | 2,313.09 MiB | 2,658.38 MiB |
| Windows combined sampled peak | 2,313.09 MiB | 2,663.07 MiB |
| Minimum sampled available system memory | 1,295.91 MiB | 422.33 MiB |

Windows measurements paired with all 32 smoke and 558 baseline samples within 109 ms. The baseline combined peaks differed by 0.18%, although the largest individual paired difference was 101.04 MiB. The system had little free headroom despite the process sum staying below the advisory target. Available memory and background conditions varied between runs. The difference in throughput cannot be attributed to the fixes.

The runs began on 27 December 2026 UTC at 15:43:42 (smoke, `473806a1-a7ae-43e2-82e2-24709b5256a6`) and 15:44:02 (baseline, `89b47cc7-6a89-448a-acd4-f694b9161600`). A separate local record contains the source and release executable hashes. The earlier runs above remain separate.
