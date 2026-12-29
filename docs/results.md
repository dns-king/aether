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

## Controlled local comparisons

On 28 December 2026 UTC, an unpublished experimental release build based on `8149565` used the same installed Q4_K_M digest on the target laptop with context 2048, temperature 0, seed 42 and CPU requested. The admission policy required at least 1024 MiB available before each call. Measurements below exclude warm-ups. An independent local recalculation checked the executable, source and input fingerprints, fixture scoring, sequence, residency, token accounting, raw timings, distributions and simultaneous working-set peaks. The previous baselines above remain separate.

Each experiment ran sequentially for three rounds using the [original prompts and validators](../fixtures/workloads/baseline.json). Aggregate generation rate divides summed generated tokens by summed backend generation time. First visible content measures the interval from dispatch to the first non-empty assistant text available to the client.

| Comparison | Tasks | Order and warm-ups |
|---|---|---|
| Streaming | capital, boxes, record, ledger-north | One warm-up per mode, then matched pairs with each mode first six times. Neither mode rendered to a terminal. |
| CPU threads | ticket, ledger-south, sum | Default, 2, 4, 6, 8, 12 in the first round, reversed in the second and mixed in the third. One ticket warm-up per block. |
| Output limits | ticket, boxes, inventory, record | One warm-up per limit, then cyclic orders of 64, 128 and 256 tokens overriding fixture limits. |

Each smoke run completed three measured calls, scored two strict passes and generated 72 measured tokens. Non-streaming median wall time was 0.970 s and streaming median wall time was 0.719 s. Median first visible content in streaming smoke was 0.176 s. The smoke run IDs were `1bd42d4d-cfee-4b9b-a0b8-1a4903f42b77` and `27cfbbfc-d09d-4a05-8ea1-7702278ae519` respectively.

### Streaming comparison

Run `c7e756e0-7457-473a-b145-49e7f54a57f2` used backend-selected threads. Each mode completed 12 resident calls with 384 generated tokens, three length stops and three strict passes. All 12 pairs matched text exactly.

| Mode | Median wall s | Mean wall s | Aggregate generation tokens/s | Median first visible s |
|---|---:|---:|---:|---:|
| Non-streaming | 4.212 | 4.547 | 7.37 | unavailable |
| Streaming | 4.869 | 5.179 | 7.81 | 0.197 |

First visible content ranged from 0.137 to 10.319 s with mean 1.082 s. The longest wait was a ledger lookup with 902 reported prompt tokens and 10.283 s of prompt evaluation. The client proxy measures when answer text became available. It cannot establish internal token timing.

Streaming minus non-streaming wall time had a paired median of −0.044 s and mean of +0.632 s. Mean differences were −0.221 s when non-streaming went first and +1.484 s when streaming went first, six pairs each. The median client minus backend interval was 0.581 ms without streaming and 0.638 ms with streaming. These observations cannot isolate streaming overhead or establish a throughput improvement.

Combined sampled working sets peaked at 2517.55 MiB. The independent Windows process sampler also observed 2517.55 MiB across 393 overlapping measured-call samples. It started after the run began, so coverage is partial. Minimum sampled available memory was 1532.82 MiB.

### CPU thread characterization

Run `0a4e5a62-1f65-4818-bd78-3dfe4923e500` completed 54 measured calls and 18 separate warm-ups. Each setting had nine measured calls, three strict passes, no length stops and 2955 reported prompt tokens. Windows launch arguments matched every explicit thread request for the corresponding runner PID. The default count remains unknown. A launch argument cannot establish actual utilization of individual threads.

| Requested | Generated tokens | Mean wall s | Median wall s | Aggregate generation tokens/s | Round rates in order | Mean system CPU % |
|---|---:|---:|---:|---:|---|---:|
| Default | 261 | 7.849 | 8.386 | 8.06 | 7.15, 7.74, 9.70 | 66.5 |
| 2 | 261 | 10.329 | 8.609 | 7.48 | 6.59, 8.09, 7.96 | 26.3 |
| 4 | 279 | 8.150 | 7.171 | 8.16 | 6.67, 9.56, 8.85 | 46.3 |
| 6 | 261 | 7.715 | 8.946 | 8.01 | 7.13, 9.54, 7.73 | 63.6 |
| 8 | 279 | 7.149 | 7.295 | 9.18 | 8.94, 8.99, 9.65 | 76.7 |
| 12 | 279 | 6.029 | 7.138 | 8.51 | 8.75, 7.81, 9.08 | 99.7 |

CPU is an arithmetic mean of per-call system averages across available samples. Each 18-token versus 24-token ledger response contributed to different output totals across settings. Generation rate leaders by round were 8, 4 and default. The lowest mean wall time occurred at 12 threads. That condition included a ledger call reporting 902 prompt tokens in 0.129 s, versus 10.307 and 9.532 s on its other two rounds. It followed consecutive 12-thread blocks. The observation is retained and its cause is unknown. Three rounds and these order and output differences leave the ranking inconclusive.

All 16 transitions between distinct requested settings coincided with a runner PID change during warm-up. Median reported load was 3.777 s across these transitions and 0.016 s across the measured calls. The repeated 12-thread block kept its runner. A pre-call resident snapshot alone did not identify reloads.

Combined working sets peaked at 2617.74 MiB, also seen in 1781 overlapping Windows samples. Available memory briefly fell to 986.81 MiB during a call and recovered above the admission threshold by the final sample. Admission does not reserve physical memory.

### Output limits

Run `b4b5b907-8409-49e0-a24e-262d18c7c884` used non-streaming calls and backend-selected threads. All 36 measured calls succeeded at the infrastructure level. The initial return from the thread sweep to default settings included a 3.906 s load during the first excluded warm-up.

| Limit | Generated tokens across 12 calls | Length stops | Strict passes | Mean wall s | Median wall s | Aggregate generation tokens/s |
|---|---:|---:|---:|---:|---:|---:|
| 64 | 516 | 6 | 3 | 4.660 | 5.568 | 9.70 |
| 128 | 873 | 3 | 3 | 7.831 | 8.461 | 9.52 |
| 256 | 945 | 0 | 3 | 8.644 | 8.373 | 9.39 |

- **Truncation decreased.** All three boxes calls hit the limit at both 64 and 128. Inventory hit it three times at 64. Both tasks stopped normally at 256.
- **Strict correctness stayed flat.** Only ticket passed, every time. For example, a 256-token boxes response included 345 with a long explanation. A record response enclosed the correct object in prose and Markdown. Both failed their unchanged output rules.
- **Longer answers generally cost more time.** Mean boxes latency rose from 7.010 to 13.888 to 16.006 s as average token counts rose from 64 to 128 to 147. Inventory means were 6.872, 12.660 and 13.877 s for 64, 119 and 124 tokens on average. Ticket stayed at five tokens and record at 39 across all limits. These observed differences do not establish a universal latency penalty for a larger ceiling.

The combined peak was 2392.85 MiB, compared with 2393.34 MiB across 1056 overlapping Windows observations. Minimum sampled available memory was 2428.60 MiB. Independent process samples used Windows working sets during measured calls, with partial time coverage and different sampling instants. Shared pages can count more than once. Background activity, power state, cache state and scheduling were uncontrolled.

## Routing and execution measurements

These are separate local release measurements on the target Windows laptop on 28 December 2026 UTC. They used unpublished changes based on `0faa4b9`. Earlier measurements above remain unchanged. The [experiment descriptions](benchmarking.md#selective-inference) define the workloads, timing boundaries and denominators.

### Routing evaluation

The first evaluation used 77 distinct cases, including 68 text inputs and nine explicit structured tasks. The router fingerprint was frozen before scoring. The input grammar and evaluation cases were authored in the same project. This is an internal test of generalization with a small, purpose-built set.

| Measurement | First evaluation | Regression after parser fix |
|---|---:|---:|
| Intent matches | 72/77 | 73/77 |
| Allowed policy selected | 72/77 | 73/77 |
| Correct intent and policy for text | 63/68 | 64/68 |
| Correct intent and policy for structured files | 9/9 | 9/9 |
| Deterministic precision | 36/36 | 37/37 |
| Deterministic recall | 36/40 | 37/40 |
| Deterministic coverage | 46.75% | 48.05% |
| Incorrect deterministic routes | 0 | 0 |
| Unnecessary model routes | 2 | 2 |
| Correct answers on selected deterministic cases | 36/36 | 37/37 |
| Median routing time | 4.5 µs | 3.7 µs |

The first run sent product wording and an instruction before a labelled tag to inference, requested clarification for “arithmetic mean”, rejected a valid key-value extraction and sent an underspecified choice to inference. The evaluation recorded policy decisions without actually calling a model. Generic extraction had taken precedence over pair extraction. The regression run corrected that rule ordering. Four misses remained in that run. The same cases were reused, so the second column of measurements has no independent held-out status.

Run IDs were `7f23bc31-a4be-4ef0-b9b1-0b4e843d136b` and `7d87da68-6765-4cb8-a4cf-2559601e9767`. Their router SHA-256 prefixes were `6704815ee424` and `5b22b2a9467f`. An independent local audit recomputed the confusion matrix, decision and answer counts, ratios, split separation and timing medians.

### In-process overhead

Run `a30aaf63-4b48-4b9d-9e34-526a7182f88a` used the corrected parser with an unreachable inference endpoint. Each value is the median of 15 batch averages, with 1000 iterations per batch. An independent check recomputed means and medians from the batch durations.

| Operation | Median µs per invocation |
|---|---:|
| Arithmetic parsing | 0.248 |
| Prepared arithmetic evaluation | 0.138 |
| Statistics | 0.093 |
| Prepared field extraction | 0.066 |
| JSON serialization | 0.099 |
| Prepared lookup | 0.063 |
| Routing including parsing | 1.367 |
| Graph construction | 0.134 |
| Validation and topological sort | 0.728 |
| Instrumented graph execution after validation | 1.344 |
| Complete routed arithmetic | 4.423 |

These are separate measurements on small inputs. They overlap and should not be added together. The full routed measurement includes request identification, trace collection and result assembly. It excludes CLI startup, file reads and terminal rendering. Timing differences at this scale depend on timer resolution and batch overhead.

### Direct versus selective inference

On 28 December 2026 UTC the existing non-streaming smoke profile completed 3/3 measured requests with two strict passes. The matched comparison used the resident `llama3.2:3b` Q4_K_M digest from the earlier comparisons, CPU requested, context 2048, temperature 0, seed 42, backend-selected threads and non-streaming generation. Admission required 1024 MiB available and an 8192 MiB working-set target. Each pair used the same original text and output limit. All residency observations reported the model resident with zero VRAM.

The first attempt (`206e695c-8e09-4a74-8236-eb57e2ece261`) stopped after 30 measured rows. A hybrid explanation reached its token limit. The graph correctly retained the computed mean and marked the result partial, but the harness stopped as if inference had failed. That run was preserved and excluded. The harness was changed to record such a result as both partial and length-limited while continuing the comparison. The prompts, generation settings, validators and routing rules stayed fixed.

The complete run (`5fbc9c5f-0d5b-4230-9304-f3abe78288c4`) comprised 57 pairs after one excluded model warm-up. There were three repetitions of 19 prompts. Direct went first in 29 pairs. The additional seven prompts had been seen in the incomplete attempt and are a repeated comparison set. They deliberately exercise supported grammar. The 12 historical prompts remained unchanged.

| Measured quantity | Direct | Selective |
|---|---:|---:|
| Attempts per condition | 57 | 57 |
| Completed without a length stop | 39 | 48 |
| Length stops, including partial hybrid outputs | 18 | 9 |
| Infrastructure failures | 0 | 0 |
| Inference calls | 57 | 36 |
| Reported generated tokens | 2391 | 1257 |
| Total end-to-end time | 272.781 s | 145.341 s |
| Strict passes | 12/45 | 27/45 |
| Sampled combined working-set peak during generation | 2642.16 MiB | 2641.35 MiB |

For this mix, selective execution avoided **21 calls (36.84%)** and **1134 reported tokens (47.43%)**. Summed wall time fell **46.72%** for a direct-to-selective ratio of **1.88×**. Strict correctness rose from 26.67% to 60.00%, an increase of 33.33 percentage points. Twelve responses per condition were unchecked. The elapsed totals by round were 88.30, 92.55 and 91.93 s for direct and 47.58, 48.45 and 49.31 s for selective.

| Workload set | Calls, direct → selective | Tokens, direct → selective | Total seconds, direct → selective | Strict passes, direct → selective |
|---|---:|---:|---:|---:|
| Historical baseline | 36 → 30 | 1119 → 912 | 129.700 → 106.281 | 12/30 → 15/30 |
| Seven additional prompts | 21 → 6 | 1272 → 345 | 143.081 → 39.060 | 0/15 → 12/15 |

**The baseline alone showed an 18.06% reduction in wall time.** Arithmetic and labelled ticket extraction accounted for the six avoided baseline calls. Boxes, inventory and the two archive lookups still used inference. The additional prompts accounted for 15 of the 21 avoided calls.

| Category | Calls, direct → selective | Tokens, direct → selective | Seconds, direct → selective | Strict passes, direct → selective |
|---|---:|---:|---:|---:|
| Arithmetic | 3 → 0 | 186 → 0 | 20.870 → <0.001 | 0/3 → 3/3 |
| Classification | 3 → 3 | 9 → 9 | 1.267 → 1.256 | 3/3 → 3/3 |
| Code | 3 → 3 | 123 → 123 | 14.256 → 14.181 | unchecked |
| Extraction | 6 → 0 | 180 → 0 | 20.630 → <0.001 | 3/6 → 6/6 |
| Factual | 3 → 3 | 9 → 9 | 1.229 → 1.483 | 3/3 → 3/3 |
| General | 3 → 3 | 153 → 153 | 17.063 → 17.536 | unchecked |
| Hybrid | 3 → 3 | 192 → 192 | 21.804 → 21.523 | unchecked |
| JSON | 6 → 6 | 309 → 309 | 34.439 → 34.336 | 0/6 → 0/6 |
| Logic | 3 → 3 | 9 → 9 | 1.240 → 1.232 | 3/3 → 3/3 |
| Lookup | 3 → 0 | 192 → 0 | 21.620 → <0.001 | 0/3 → 3/3 |
| Math | 6 → 3 | 384 → 192 | 43.396 → 21.972 | 0/6 → 3/6 |
| Retrieval | 6 → 6 | 138 → 138 | 17.629 → 17.924 | 0/6 → 0/6 |
| Statistics | 3 → 0 | 192 → 0 | 21.324 → <0.001 | 0/3 → 0/3 |
| Structured | 3 → 0 | 192 → 0 | 21.849 → <0.001 | 0/3 → 3/3 |
| Summary | 3 → 3 | 123 → 123 | 14.167 → 13.896 | unchecked |

Of 21 deterministic results, 18 passed strictly. The remaining three returned the numeric mean as `9.0` when the exact-text validator required `9`. The statistics time savings therefore include three failed answers. As a separate sensitivity check, excluding that entire task from both arms gives 251.457 s direct and 145.341 s selective. All three selective hybrid requests preserved the mean of 12 and returned null explanations after length stops. The experiment establishes no improvement in explanation quality.

Median observed routing took 8.9 µs across the selective calls. Median end-to-end time on the 21 deterministic paths was 27.3 µs. Generation monitoring was skipped for deterministic tasks. Across inference samples the minimum available memory was 1673.08 MiB. A separate Windows process sampler observed a combined peak of 2642.67 MiB across 1386 overlapping samples. Sampling started after the run began. Peaks do not measure total physical memory consumption.

An independent local recalculation checked plan and executable fingerprints, prompts, limits, order, residency, calls, reported usage, strict scores, paired deltas, category totals and reduction formulas. The two conditions share a model and may reuse prompt computation. Three rounds on one laptop, the selected task mix and instrumentation costs limit generalization.

### Regression after grammar and scalar display changes

The router now accepts two-number product phrases, arithmetic mean wording and instructions before labelled fields. Bare choice questions request clarification. Run `63cbb8dc-a532-4028-bedc-629ba0813de7` (router SHA-256 prefix `99787f1b34f9`) matched the expected intent and allowed policy on all 77 cases. All 40 deterministic answers passed, with zero unnecessary model routes. Median routing time was 2.1 µs. These cases informed the changes, so this measures regression coverage only.

Plain-text scalar output now omits a trailing `.0`. All three repetitions of the mean prompt returned `9` and passed the original exact-text check. The 57-pair rerun `ffed387a-c2a1-4fd4-b0ac-f1e047d05964` used the same prompts, validators and limits. One direct warm-up loaded the model and was excluded. All measured model calls observed a resident model.

| Measurement | Direct | Selective |
|---|---:|---:|
| Strict matches | 12/45 | 30/45 |
| Inference calls | 57 | 36 |
| Reported generated tokens | 2391 | 1257 |
| Total wall time | 282.769 s | 156.049 s |

All 21 deterministic answers passed strict scoring. Twelve responses per condition were unscored, including three selective hybrid responses with incomplete explanations. The 44.81% wall-time reduction applies to this workload. An independent recalculation verified the recorded decisions, answers, timings and token counts.

### Short explanations for computed statistics

In paired regression run `8e9db77a-2c83-4448-a733-0b4350a5ab68`, the model received the final statistic and a one-sentence instruction. All three selective repetitions of the same mean task completed in 18 tokens each under the unchanged 64-token limit. Each made one generation, retained the computed mean of 12 and described it as the average. Direct inference hit the limit in all three repetitions. This checks completion on one repeated prompt. Explanation quality remains outside strict scoring.

Across 57 pairs, direct and selective execution used 57 and 36 calls, 2204 and 1112 generated tokens, and 250.634 and 133.016 seconds respectively. Strict matches were 12/45 and 30/45. Six selective responses still reached the generation limit on other tasks. No selective hybrid result was partial. Direct output lengths also changed from the previous run, so the overall timing and token differences cannot be attributed solely to the prompt change.
