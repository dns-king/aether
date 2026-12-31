# Local inference on the i5-12450H

See [matched experiments](#matched-experiments) for the latest cross-component comparisons. Earlier measurements below retain their original workloads and configurations.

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

## Local retrieval

On 29 December 2026 the Windows CPU release build used the [pinned adapter and local MiniLM checkpoint](retrieval.md) with 384-dimensional normalized FP32 embeddings and batches of four. The [protocol](benchmarking.md#local-retrieval-experiments) fixes candidate depth at 20 and uses equal reciprocal rank weights with k = 60. One run used 120 synthetic documents, one chunk each. The comparisons below are exploratory. Topics share templates and the data do not represent arbitrary repositories.

### Ranking

All 292 rankings used zero generation calls. Quality averages cover 65 positive questions. Latency includes all 73 questions. The last three columns show median query embedding, median ranking and p95 ranking time in milliseconds. The process shared a resident index and peaked at a sampled 128.92 MiB.

| Method | R@1 | R@3 | R@5 | R@10 | P@5 | MRR | nDCG@5 | Embed | Median | p95 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| BM25 | .6250 | .7058 | .8019 | .9538 | .3354 | .8373 | .8373 | 0 | .0104 | .0391 |
| Dense | .7019 | .8750 | .9250 | 1 | .3600 | .9333 | .9505 | 11.56 | 11.66 | 16.50 |
| BM25 + dense | .7173 | .8288 | .9096 | 1 | .3569 | .9296 | .9417 | 11.19 | 11.25 | 16.49 |
| Both + identifiers | .6404 | .8288 | .9096 | .9846 | .3569 | .8904 | .9133 | 11.40 | 11.54 | 17.41 |

| MRR by family (13 each) | BM25 | Dense | Two lists | Three lists |
|---|---:|---:|---:|---:|
| Keyword | 1 | 1 | 1 | .8846 |
| Identifier | 1 | .7051 | 1 | 1 |
| Paraphrase | .2249 | .9615 | .6866 | .6442 |
| Mixed | .9615 | 1 | .9615 | .9231 |
| Ambiguous | 1 | 1 | 1 | 1 |

BM25 returned candidates on one of eight unsupported questions. Each dense method returned candidates on all eight. Dense search had the highest measured MRR and paraphrase recall at five (1 versus .3846 for BM25). Adding identifiers moved the right document from first to second on three keyword queries about timers, cables and gateways. The third list can reward shared technical terms while filtering a frequent station name. The three lists also lost ground on mixed questions and paraphrases. No thresholds or weights were tuned on these outcomes.

### Incremental indexing

| Phase | Time (ms) | Embedded | Reused | SQLite bytes |
|---|---:|---:|---:|---:|
| Initial | 1667.58 | 120 | 0 | 598016 |
| Unchanged | 37.56 | 0 | 120 | 598016 |
| Edit 12 | 223.79 | 12 | 108 | 602112 |
| Add one | 104.64 | 1 | 120 | 606208 |
| Delete it | 58.80 | 0 | 120 | 606208 |

Compared with initial construction, editing 12 files avoided 108 embeddings and took 86.6% less elapsed time in this single sequence. Deletion retained allocated pages. The sampled process peak was 130.73 MiB.

### Resident hybrid scaling

Model initialization took 294.87 ms once. Each size used one first query and 30 distinct warm queries. All latency columns are milliseconds. Tail estimates are unstable at these sample counts.

| Chunks | Build (s) | Docs/s | Embeddings/s during encoding | Vector bytes | SQLite bytes | Reopen | First | Median | p95 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 100 | .490 | 204.1 | 234.6 | 153600 | 495616 | 1.79 | 8.99 | 7.94 | 11.31 |
| 1000 | 5.325 | 187.8 | 207.8 | 1536000 | 4681728 | 17.62 | 15.46 | 10.40 | 14.71 |
| 10000 | 52.106 | 191.9 | 211.7 | 15360000 | 46522368 | 270.01 | 14.52 | 16.29 | 23.50 |

At 10,000 chunks, scanning took 3.18 s, chunking 1.41 s, embedding 47.25 s and persistence .28 s. Median query embedding took 11.96 ms, lexical ranking 1.23 ms, similarity 2.97 ms, top-k .36 ms, fusion .018 ms and evidence selection with verification .017 ms. Component medians need not sum to the median total. The sampled AETHER peak across sizes was 158.20 MiB with at least 4855 MiB available at sample times. Fresh CLI commands must also pay startup and reopening costs. These short synthetic records do not predict long-document throughput.

Windows process counters in separate one-query CLI launches against the 120-document index reported peak working sets of 17.57 MiB (lexical), 194.39 MiB (dense), 194.31 MiB (two lists) and 194.31 MiB (three lists). These include startup. The periodic sampler can miss short-lived peaks. A fresh process found the edited records and no identifier match for the deleted file. Dense neighbours for the deleted term still existed, but all referenced current files.

### Grounded answers

The CPU comparison used Ollama 0.40.25, `llama3.2:3b` Q4_K_M (digest `a80c4f17acd55265feec403c7aef86be0c25983ab279d83f3bcd3abbcb5b8b72`), context 2048, temperature zero, seed 42 and a 48-token limit. All 57 measured calls completed with the model resident before and after each call. The table excludes warm-up. Times are totals for 15 questions per arm. Direct preparation includes no search. Oracle skips generation on the three unsupported questions.

| Condition | Source hits / 12 | Strict facts / 12 | Strict total / 15 | Calls | Prompt / output tokens | Preparation (ms) | Generation (s) | Total (s) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Direct | 0 | 0 | 0 | 15 | 736 / 45 | 0.07 | 8.60 | 8.60 |
| BM25 | 12 | 4 | 7 | 15 | 4561 / 109 | 1.40 | 45.79 | 45.80 |
| Three lists | 12 | 7 | 10 | 15 | 4572 / 104 | 170.44 | 38.51 | 38.68 |
| Oracle control | 12 | 12 | 15 | 12 | 1586 / 96 | 0.21 | 14.40 | 14.40 |

Both search arms supplied five passages and cited the relevant first passage on every answerable question. Each returned valid identifiers on 15/15 questions, including all three without support. Oracle supplied one passage per answerable question and had 12/12 valid references. No arm invented a bracket identifier. BM25 missed eight strict answers despite finding the source. Seven were UNKNOWN with a citation and one contained the right code in a sentence. All five three-list misses were UNKNOWN with a citation.

Strict answer scoring removes recognized references. The separate abstention counter requires bare `UNKNOWN`. Both retrieval arms earned three answer matches on unsupported questions with cited UNKNOWN but zero bare abstentions. Direct returned punctuated variants on all 15 and earned no strict matches. Only oracle recorded three correct bare abstentions. All arms recorded zero incorrect bare abstentions. The incorrect non-abstention proxy was 15/15 direct, 8/15 BM25, 5/15 three lists and 0/15 oracle. It overstates factual fabrication because of formatting. Neither a valid label nor an exact answer proves semantic grounding.

The sampled AETHER peak was 131.18 MiB. AETHER plus candidate Ollama processes peaked at 3133.63 MiB with a minimum 2082.34 MiB available. Attribution was partial. One small rotating comparison cannot establish a latency advantage or isolate the effect of passage order.

### Multilingual probe

With local `intfloat/multilingual-e5-small` the dense first result matched 14 of 16 labels across six documents. Same-language searches matched 6/6 (one each for English, German, Spanish, Greek, Japanese and Hebrew). English to each other language matched 5/5. The reverse direction matched 3/5, missing Greek and Hebrew. Each direction had one query per language pair. Dense MRR was .9167 and median ranking took 34.53 ms. Initialization took 2.65 s and the sampled process peak was 1037.86 MiB. Both fusion variants matched 8/16 at rank one. The generic lexical tokenizer matched 6/16 and is a weak multilingual control. No general language ranking follows from these examples.

### Reproduction and checks

The release measurements used the source tree based on `fd288478d49ec9423223c0b4553014702c39a825` with local changes. Source SHA-256 was `ec1d068a7e337828bd0f669d40f80137e30af99859902d0e8315d02f035bb728` and executable SHA-256 was `9dc5752d52ac36514cd6e37953ec3f6f279f9e9552c0d4d0670bcd8ca4cf750b`. The [retrieval guide](retrieval.md) identifies the provider and checkpoints. Independent checks recomputed ranking metrics, checked SQLite integrity and vector lengths, norms and checksums, and reconciled QA scores and token totals with individual records.

The lightweight regression matched all 77 routing cases and 40 checked deterministic outputs. A real chat passed. All three measured direct smoke calls completed and two passed the strict checks. The remaining answer included 227 with explanatory text.

## Context selection and grounded answers

The [context studies](benchmarking.md#context-and-memory-studies) used the same CPU laptop, pinned MiniLM embeddings for hybrid retrieval and local Ollama 0.40.25 with the same llama3.2:3b digest as the retrieval comparison. Each measured chat ran with a resident model, temperature zero, seed 42, 2048 context and 48 output tokens. These are separate runs. Wall times below start with selection on a frozen ranking and include the generation call when made. They exclude model startup, index load, one-time candidate ranking and warm-up.

### Selection without generation

Eight policies ran on 16 development and 64 held-out cases, with one query embedding per case and no extra embeddings or chat calls for optimization. The table covers held-out cases. Recall and complete coverage use 56 cases requiring evidence, including eight conflicts requiring both passages. Precision averages over returned sets including the unsupported questions. Bytes and passage counts are per-query means. Time is median optimizer duration in microseconds.

| Policy | Recall | Precision | Complete sets | Passages | Evidence bytes | Prompt bytes | µs |
|---|---:|---:|---:|---:|---:|---:|---:|
| Legacy | .857 | .200 | 48/56 | 4.81 | 218.9 | 603.0 | 59.8 |
| One | .625 | .672 | 27/56 | 1.00 | 39.7 | 378.1 | 46.8 |
| Three | .857 | .333 | 48/56 | 3.00 | 133.6 | 496.0 | 56.2 |
| Five | .857 | .200 | 48/56 | 4.81 | 218.9 | 603.0 | 63.8 |
| Cost | .857 | .200 | 48/56 | 4.98 | 175.8 | 562.0 | 70.5 |
| MMR | .857 | .200 | 48/56 | 4.84 | 238.6 | 623.2 | 87.8 |
| Knapsack | .857 | .230 | 48/56 | 4.09 | 186.9 | 562.5 | 254.8 |
| Adaptive | .732 | .415 | 35/56 | 2.19 | 108.2 | 460.8 | 63.7 |

All methods retrieved at least one required fact on all eight multi-source cases. One passage covered neither complete pair in the two development cases and none of the eight held-out pairs. Adaptive covered four held-out pairs and missed the full evidence set for every conflicting pair. All other policies covered all eight pairs in each category. Every policy failed the eight limited cases because the required chunk exceeded the 160-byte cap. The largest measured DP array occupied 150,624 bytes. Sampled peak AETHER working set for the full run was 184.71 MiB.

### Historical width comparison

Each prefix contained the relevant first passage on all 12 answerable questions. The table reports strict answer matches, mean serialized prompt bytes, backend token totals and seconds across all 15 questions. Oracle skipped the three unsupported calls. Counts reported by the backend can depend on caching.

| Evidence | Facts | Total | Bytes | Prompt / output tokens | Prompt processing | Wall |
|---|---:|---:|---:|---:|---:|---:|
| One | 12/12 | 14/15 | 514.7 | 1974 / 116 | 4.61 | 17.81 |
| Two | 0/12 | 3/15 | 696.1 | 2619 / 90 | 10.66 | 20.89 |
| Three | 3/12 | 6/15 | 877.9 | 3269 / 96 | 12.24 | 22.94 |
| Five | 7/12 | 10/15 | 1243.2 | 4572 / 104 | 19.85 | 31.56 |
| Oracle | 12/12 | 15/15 | 480.1 | 1586 / 96 | 3.10 | 13.91 |

One passage reduced evidence bytes by 80.07%, prompt bytes by 58.60% and wall time by 43.59% versus five. On nine questions both answered correctly, wall time fell 49.93%. Strict factual accuracy rose 41.67 percentage points. Five factual misses became correct, but the airport question regressed to a cargo code with a valid citation. All four ranked arms emitted valid references on 15/15, including the unsupported questions. There were no bare model abstentions. Cited UNKNOWN appeared on 0, 12, 9 and 5 answerable questions at widths 1, 2, 3 and 5. Oracle produced three deterministic abstentions. This narrow workload always places the right passage first.

### Controlled distractors

Each row uses the same 12 numeric questions. The designated passage appears first. Additional texts include similar identifiers, other entities and contradictory values. All responses contained valid citation identifiers. Adding passages also changes length. There was no matched-length control.

| Distractors | Strict facts | Cited designated passage | Mean prompt bytes | Prompt tokens | Prompt processing (s) | Wall (s) |
|---|---:|---:|---:|---:|---:|---:|
| 0 | 12/12 | 12 | 449.5 | 1429 | 3.55 | 11.04 |
| 1 | 11/12 | 12 | 520.6 | 1687 | 5.35 | 13.17 |
| 2 | 11/12 | 11 | 591.8 | 1945 | 6.00 | 13.95 |
| 4 | 11/12 | 12 | 734.2 | 2462 | 9.67 | 17.62 |

Only the Juno filter question regressed. With one or four distractors it received cited UNKNOWN. With two distractors the model selected 769 hours from a conflicting statement instead of the designated 398. The text itself did not establish which conflicting source to trust. No incorrect number was attributable to a different entity in these arms. All four arms generated 72 output tokens each. This sensitivity was much smaller than on the historical code questions.

### Position with fixed membership

Every arm used the same five passages per question and reported 2,462 prompt evaluation tokens in aggregate. Moving the designated source also changes its citation label. Counts are out of 12.

| Position | Strict facts | Cited designated passage | Wrong number | Bare UNKNOWN | Cited UNKNOWN | Prompt processing (s) | Wall (s) |
|---|---:|---:|---:|---:|---:|---:|---:|
| First | 11 | 12 | 0 | 0 | 1 | 10.34 | 18.37 |
| Middle | 5 | 10 | 1 | 1 | 5 | 13.87 | 21.47 |
| Last | 1 | 8 | 3 | 0 | 8 | 11.07 | 19.08 |
| Seeded shuffle | 5 | 8 | 3 | 1 | 3 | 13.54 | 21.35 |

Moving the designated source from first to last lost ten correct answers and gained none. No arm used an unknown label. Eight responses cited the designated last source, yet only one met the answer contract. Shared templates and contradictory passages limit generalization. The reported distractor and position runs followed a scoring correction that separates numeric keys from questions whose expected answer is UNKNOWN. The reruns matched all 96 earlier prompt hashes and response texts. They are repeated observations of the same questions.

### Grounded selection on two held-out families

The 16 questions included 12 factual requests, two source conflicts and two unsupported questions. All 64 selected contexts matched the frozen ranking and prompt fingerprints from the generation-free run. Means include the constructed prompts for skipped calls. The reported backend token totals include only executed calls.

| Policy | Factual / 12 | Strict total / 16 | Calls | Invalid labels | Mean bytes | Prompt / output tokens | Wall (s) |
|---|---:|---:|---:|---:|---:|---:|---:|
| Legacy | 2 | 4 | 16 | 6 | 594.1 | 2685 / 131 | 25.40 |
| One | 2 | 4 | 16 | 0 | 376.9 | 1638 / 129 | 17.81 |
| Three | 2 | 6 | 12 | 0 | 510.1 | 1730 / 86 | 17.45 |
| Adaptive | 4 | 8 | 16 | 0 | 481.2 | 2085 / 119 | 19.01 |

Adaptive selected one to four passages and gained two arrival-code matches plus two correctly formatted unsupported answers with no paired losses versus legacy. That is a 25 percentage point gain overall and 16.67 points on facts. Adaptive used 39.54% fewer evidence bytes and 19.01% fewer prompt bytes. Wall time fell 25.18% overall and 19.10% on the four questions both got right. The one-passage and legacy conditions got different questions right with no common successes. Three passages triggered four deterministic skips, including two unsupported requests whose retrieved colour conflicts were unrelated to the question. The conflict rule can therefore be overbroad. Strict misses also included correct port numbers prefixed by extra words and invalid citation ranges. Only two families were tested. This result does not outweigh the evidence coverage losses on the larger set.

### Selective memory

Six synthetic lookups with memory disabled supplied nothing. With explicit scoped memory, three of three expected items were supplied and the other three requests returned none. Precision and recall were both 1.0, and contamination was 0/3. Precision and contamination were undefined in the disabled arm. Lookup and context assembly together took 4.09 ms enabled and 0.085 ms disabled in aggregate. The stored data contributed 57 raw prompt bytes across the six requests. There were no chat calls in either arm.

Duplicate and conflicting writes were rejected. Expired and unrelated records stayed out. A changed reference became stale, its explicit replacement became invalid after deletion, and forgetting did not restore an older value. Separate CLI processes verified these behaviours against a disposable store. This experiment measures information availability and lifecycle correctness. It did not evaluate an effect on generated answer quality.

### Prompt compactness

With the same five passages, order and labels, the historical prompt produced 7/12 strict facts and 10/15 overall. The compact prompt produced 1/12 strict facts and 4/15 overall. The three unsupported requests all produced bare UNKNOWN under the compact template, compared with zero under the historical template. Neither template produced invalid bracket labels.

| Prompt | Mean bytes | Prompt / output tokens | Prompt processing (s) | Generation including prompt (s) | Wall (s) |
|---|---:|---:|---:|---:|---:|
| Historical | 1243.2 | 4572 / 104 | 39.04 | 50.91 | 50.91 |
| Compact | 1112.2 | 4227 / 193 | 41.42 | 63.63 | 63.64 |

The compact prompt reduced bytes by 10.54% while wall time increased 24.99%. The four questions both answered correctly took 8.81% less time in aggregate with compact prompts. Timing varied substantially between runs. Compare arms within the same run.

A separate post hoc check required exactly one standalone uppercase letter followed by five digits matching the expected code. Historical responses contained the expected code in 7/12 cases and compact responses in 12/12. Eleven compact responses included a relevant reference but added words or punctuation. The one strict compact fact omitted a citation. The original scoring contract was unchanged. Extracting a code does not verify surrounding statements.

### Measurement boundaries

The initial width and selection runs used source fingerprint prefix `87cd4d1a89`. The corrected controls, grounded subset, memory and compactness runs used `9f2dc3660f`. The latter also checked live reference files and added the three-passage control. Repeating selection reproduced all 640 prompt hashes with no generation. The historical template reproduced all 15 width-five prompt hashes. Final selection measured 48.5–266.2 µs median across policies, with a 190.30 MiB sampled AETHER peak.

For a descriptive paired check, resampling question IDs 2,000 times with seed 42 gave a central 95% range of 0 to +53.3 percentage points for one versus five passages on total strict width accuracy. Last versus first gave −100 to −58.3 points on the controlled position task. Templates are shared, so even distinct questions can be dependent. Two held-out families are insufficient for meaningful family-level uncertainty estimates. These comparisons do not establish a universal policy.

Across the reported studies, sampled AETHER plus candidate backend working sets peaked at 4015.81 MiB. Minimum sampled available memory was 1790.47 MiB. Attribution was partial and sampling can miss spikes. A resident Ollama process may be counted even in a generation-free study.

## Structured verification

The [verification studies](benchmarking.md#verification-studies) used a release build on the same CPU laptop. The rules were fixed before scoring. The synthetic split tests a small grammar. The five held-out subjects use new values but share most variation types with development. These are not 150 independent language understanding tasks.

### Offline correctness

All 150 held-out outcomes matched the assigned terminal class. There were 40 supported, 30 contradicted, 15 insufficient, five conflicting, 15 unverifiable, five format failures, 35 citation failures and five incomplete responses. Each class had precision and recall of 1.0 and macro F1 was 1.0. Supported precision was 40/40. **Decision coverage was 70/150 (46.7%)** and 15/150 were unverifiable. No correct control was rejected. Median full verification was 2.5 µs and p95 was 5.2 µs. This timing excludes file loading, JSON input parsing and generation.

| Acceptance condition | Accepted | Accepted outside the supported class | Risk among accepted |
|---|---:|---:|---:|
| Existing label check with coverage | 125 | 85/110 | 68.0% |
| Structured match on cited passages | 45 | 5/110 | 11.1% |
| All supplied passages and conflict checks | 40 | 0/110 | 0% |

The five additional rejections were omitted contradictory assertions. The 110 negative examples include structurally invalid and incomplete answers. Label validity alone was never intended to test truth. All 65 designated mutations were rejected, five each for changing the number, entity, field, citation, conflict, negation, source availability, unit, magnitude, similar identifier, boolean, memory freshness and source version. All 40 supported controls were retained, including equivalent unit conversions and decimals. These controls overlap the correctness study. The offline checks made zero language calls.

### In-process coordination

Median microseconds over 100 observations per arm after five warm-up rotations. Direct primitives omit routing and packaging. The ordinary graph already coordinates typed nodes. The last column includes the verification adapter. Retrieval-only returns an unverified evidence object. The evidence workload also checks a supplied candidate.

| Workload | Direct primitive | Ordinary graph | Checked graph | Checked graph validation alone |
|---|---:|---:|---:|---:|
| Arithmetic | 0.6 | 5.3 | 9.3 | 1.5 |
| Statistics | 0.1 | 5.4 | 9.1 | 1.5 |
| Construction | 0.3 | 4.6 | 8.6 | 1.5 |
| Lookup | 0.3 | 4.5 | 8.6 | 1.4 |
| Retrieval | 7.9 | 90.6 | 115.3 | 2.7 |
| Evidence | 24.5 | 108.6 | 161.3 | 2.8 |

No model initialization or generation was required. The extra processing increased median time on every workload. These single-machine observations include trace accounting and do not guarantee specific latency.

### Candidate replay and real QA

Offline replay reconstructed 94 candidate prompts from the prior compactness and optimizer QA studies, verifying their hashes and original strict scores. Withheld answers score as UNKNOWN. The historical and compact totals went from 10 and 4 to 10 and 3 out of 15. Legacy, one, three and adaptive went from 4, 4, 6 and 8 to 4, 5, 4 and 6 out of 16. The narrow identifier projection added no correct answers. One-passage replay gained an abstention. It also accepted “red” for the Coral workshop from the only supplied record. The corpus contained a conflicting color assignment outside the selection. This produced one error among three substantive answers, even though the source matched the claim. The verifier missed valid facts outside its grammar.

On a separate live hybrid run with the original MiniLM and llama3.2:3b settings, all five scoring stages returned 7/12 facts and 10/15 total. The seven substantive answers were correct. Coverage was 46.7%, selective risk 0/7, correct abstentions 3/3 and incorrect abstentions 5/12. No initial errors were repaired and no correct answers were lost. These counts use strict label-stripped answers and do not imply that raw abstentions were bare. There were 15 query embeddings, 15 measured generations, 104 generated tokens and no additional calls. Median replay verification was 34.7 µs. End-to-end measured request time summed to 64.597 s. Reconstructing the pre-check portion from node times gave 64.580 s. The difference includes bookkeeping. Sampled peak AETHER working set was 129.95 MiB, peak with backend candidates 2,911.26 MiB and minimum available memory 2,399.32 MiB. Attribution is partial.

### Bounded recovery

Eight controlled initial candidates scored 2/8 before checks, 2/8 with verification, 3/8 after projection, 5/8 after deterministic recovery and 6/8 after the permitted retry. Original scoring accepted a correct value with the wrong citation. Verification rejected it and source extraction later restored the value with a supporting reference. The final policy recovered four errors with no net loss of previously correct values. It returned three substantive answers, all correct, with three correct abstentions and two incorrect abstentions. The context byte limit and missing second required source remained unresolved.

Six cases entered the evidence step, including two with initially correct strict scores. One was a wrong citation and one was already an appropriate abstention. One extra real generation used six tokens and recovered a lower-ranked fact. The two expansions added 53 serialized bytes in total. The measured final requests took 2.126 s, almost entirely the retry. The synthetic first responses cost no model time. Counting the full incremental time across four recovered cases gives about 531 ms per recovery, dominated by this single observation. Peak AETHER working set was 21.62 MiB and minimum available memory was 2,433.62 MiB. Both live studies excluded one warm-up apiece. These small results do not justify enabling recovery or verification by default.
## Native CPU pilot

These local release measurements used an i5-12450H, Llama 3.2 3B Instruct Q4_K_M (GGUF SHA-256 prefix `dde5aa3fc5ff`), Rust binding 0.1.161 and Ollama 0.40.25. The [method and metric definitions](cpu-scheduling.md) apply. The release source fingerprint began `d9bdbd8c93db`. The [native build](native-inference.md) used CPU kernels only.

Native smoke completed three measured calls with two exact passes. The arithmetic result contained 227 plus explanatory prose, which failed the integer-only check. The other two returned the required ticket and routing label. Native sampled peak reached 3532 MiB.

### Same weights, partially matched execution

The Ollama model layer matched the native file. Each backend processed five logical messages three times with a 2048 context, greedy sampling and four requested threads. Native ran before and after the Ollama block. Each newly loaded block had five excluded warm-ups. The table gives median request wall milliseconds, excluding separate native discovery.

| Workload | Native | Ollama | Byte-identical pairs |
|---|---:|---:|---:|
| Capital | 614 | 380 | 3/3 |
| Medium lookup | 1744 | 687 | 0/3 |
| Long lookup | 5240 | 715 | 0/3 |
| Counting to a 24-sample cap | 2962 | 2715 | 3/3 |
| Cited port | 1411 | 787 | 0/3 |

Native totaled 36.01 s versus 16.64 s across the 15 measured calls per backend. Peak working set was 3548 MiB for AETHER native versus 2375 MiB for AETHER with Ollama candidates. Native passed 12/12 scored cases and Ollama 3/12. Ollama produced refusals on both synthetic lookup prompts and added punctuation after the correct citation. The counting case measures work and has no answer score. These repeated prompts do not estimate general accuracy.

This is a tier 2 comparison. Ollama reported higher prompt counts, different outputs and much shorter evaluation times for some repeated inputs. Server cache behavior, template formatting, kernel builds and timing boundaries remain uncontrolled. The data do not establish an HTTP cost or an inherent backend ranking.

### Independent thread settings

Each condition had one warm-up per workload and two measured rounds with rotated order. All output hashes matched across settings for each workload and round. Rates below are medians. Prompt throughput uses 311 evaluated prompt tokens. Decode throughput uses 23 continuing evaluations for the 24-sample counting workload.

| Prompt / generation | Prompt tokens/s | Decode tokens/s |
|---|---:|---:|
| Library defaults (4/4) | 60.57 | 9.41 |
| 4/4 | 67.70 | 9.38 |
| 8/4 | 67.60 | 9.31 |
| 8/8 | 71.39 | 9.34 |
| 12/4 | 73.71 | 9.64 |
| 12/8 | 78.55 | 9.27 |
| 12/12 | 64.49 | 7.41 |

The 12/8 prompt rate exceeded explicit 4/4 by 16%. The 12/4 decode rate exceeded explicit 4/4 by about 3%. The difference between default and explicit 4/4 illustrates the uncertainty. There is no demonstrated universal optimum.

### Context capacity and logical batch size

Each study used identical 311-token inputs and two sampled tokens including EOG. Answers matched across conditions. Values are medians from two measured rounds per setting after warm-up.

| Context | Estimated KV MiB | Allocation working-set delta MiB | Request peak MiB | First visible ms |
|---:|---:|---:|---:|---:|
| 1024 | 112 | 116 | 3771 | 4639 |
| 2048 | 224 | 228 | 3659 | 4639 |
| 4096 | 448 | 452 | 3771 | 4818 |

The allocation delta uses snapshots after dropping the old context and immediately after creating the new one. Request sampling starts before replacement and can include the preceding context. The close KV estimates describe this architecture and representation only.

| Logical batch | Submissions | Prompt tokens/s | First visible ms |
|---:|---:|---:|---:|
| 64 | 5 | 69.71 | 4579 |
| 128 | 3 | 68.07 | 4691 |
| 256 | 2 | 69.68 | 4584 |
| 512 | 1 | 70.62 | 4519 |

Micro-batch size stayed at 64 with 8 prompt and 4 generation threads. Median peaks stayed within 1 MiB of 3538 MiB. The 1.3% endpoint rate difference is small relative to variation between rounds. Allocation-level temporary memory was unavailable.

### Experimental prefix reuse

A single measured round after warm-up paired nine fresh and nine cached requests. All nine pairs matched in sampled token IDs and output bytes. Both conditions passed 6/9 strict answers. A partial-prefix request produced a truncated refusal and two color answers differed from the expected capitalization.

| Input | Reused tokens | Fresh wall ms | Cached wall ms |
|---|---:|---:|---:|
| Identical 311-token prompt | 310 | 4800 | 245 |
| Changed question suffix | 300 | 5115 | 918 |
| Shorter prompt | 41 | 1172 | 491 |
| Changed system | 0 | 1227 | 1210 |
| Changed scope | 0 | 1350 | 1198 |

Across all nine requests, newly evaluated input fell from 1206 to 539 tokens. Summed wall time fell from 20.23 to 10.24 seconds. The repeated long prefix accounts for most of the savings. Sampled peaks differed by less than 1 MiB. Token identity also limited reuse after a citation remap to six shared initial tokens. This synthetic sequence establishes a workload-specific result. Prefix reuse stays disabled by default.

### End-to-end checks

A separate one-pass check used the same three synthetic documents, hybrid MiniLM index, 2048 context, 48-token cap per call and four requested threads. Native used an unreachable HTTP endpoint and exact-fit admission on the verified question. Each CLI invocation created a fresh process. The Ollama runner could remain warm across CLI invocations. These are functional checks with different startup costs.

| Case | Native | Ollama | Calls per backend |
|---|---|---|---:|
| Deterministic multiplication | 36 | 36 | 0 |
| Hybrid search | Three records | Three records | 0 |
| Integer-only direct request | Truncated | Truncated | 1 |
| Calculation with explanation | 36 with a restatement | 36 with an incorrect addition explanation | 1 |
| Grounded port question | 310 [S1] | UNKNOWN [S2] | 1 |
| Top-one selection | 310 [S1] | Port 310 [S1] | 1 |
| Structured verification | Accepted 310 | Abstained | 1 |
| Explicit expansion and retry | Accepted 397 | Abstained | 2 |

The verified native invocation took 12.87 s including process startup, loading, retrieval and verification. Backend wall was 2.40 s. The corresponding Ollama invocation took 1.70 s with 0.89 s backend wall. In the retry case native initially abstained, expanded the evidence, then accepted a value bound to [S2]. The two calls spent 14 sampled tokens against a shared maximum of 96. Ollama used 12 and abstained. One synthetic example cannot establish a recovery rate.

## Frozen lexical policy

The [policy study](policy-evaluation.md#cpu-study) held out 180 synthetic questions across 18 scenarios. A training-selected MMR strategy scored 0.3348 mean utility, the frozen learned strategy 0.3060 and Adaptive 0.2825. Oracle utility reached 0.3864. Learned selection saved 15.45% of MMR evidence bytes but reduced complete coverage from 60/162 to 54/162. Its paired utility difference against MMR was −0.0287 (scenario bootstrap 95% interval −0.0481 to −0.0102). Fallback occurred on 82/180 questions and 108/120 shifted questions.

A separate native replay of 18 questions from this test set scored 6/18 strict total for learned and Adaptive and 5/18 for MMR. Each reached only 1/12 on strict factual answers. Median feature extraction plus decision took 10.8 µs in process. The evidence does not justify enabling learned selection by default. Historical retrieval and answer studies used different fixtures and remain separate.

## Matched experiments

These release measurements use paired questions on the same CPU. The [study tables](ablation-studies.md) give costs and cohort details. Intervals are paired 95% bootstrap intervals for candidate minus baseline. The last column gives the profile and optional `--only` filter for the [PowerShell commands](reproducibility.md). Use the full offline command for retrieval with MiniLM.

| Experiment | Baseline → candidate | Workload and count | Outcome | Uncertainty and limits | Reproduce |
|---|---|---|---|---|---|
| Synthetic routing | Held-out labels → router | 77 requests | 77 agreements, 40/40 labelled tool answers | Fixed cases | offline |
| Synthetic verification | Expected → actual verdict | 60 development and 150 held-out | 210 matches | Includes designed mutations | offline |
| New retrieval | BM25 → hybrid | Collections, 108 labelled of 120 | MRR@10 .7643 → .8653 | +.0662 to +.1395, 12 scenarios, higher latency | offline |
| Reproduced policy | MMR → frozen | Original test, 180 | Utility .3348 → .3060 | −.0477 to −.0098, lexical candidates | offline --only test |
| Reproduced shift | MMR → frozen | Shift, 120 | Utility .2442 → .1876 | −.0892 to −.0235, same generator | offline --only shift |
| New generalization | MMR → frozen | Collections, 120 | Utility .5732 → .5814 | +.0044 to +.0118, fallback on 106 | offline |
| New budget test | MMR → 128 more prompt bytes | Original, 162 requiring evidence | 60 → 67 complete | Mean raw evidence +28 B across all 180, no generation | offline --only test |
| Diagnostic coverage oracle | Frozen → any eligible action | Original, 162 requiring evidence | 54 → 61 complete | Uses labels, upper bound at fixed budget | offline --only test |
| Live QA | MMR → frozen → gold | 18 held-out triples | Strict 5 → 6 → 3 | First two reproduced, gold vs MMR −38.9 to +16.7 pp | controlled --only qa |
| Live verification | Unchecked → verified → bounded recovery | Same 54 outputs | End-to-end strict 14 → 0 → 0 | Zero acceptances, conditional risk undefined | controlled --only qa |
| Live selective | Direct → selective | 19 mixed native prompts | 114.17 → 75.10 s, 5 → 10 of 15 strict | −3.49 to −.80 s per prompt, seven tool requests | controlled --only selective |
| Live output budget | Direct → 16-token cap | Same 19 prompts | 715 → 237 generated tokens | Truncations rose from 4 to 12 | controlled --only selective |
| Live prefix | Disabled → enabled | Nine prompts twice | 2412 → 1078 new tokens, 18/18 identical | −2246 to −76 ms per prompt, shared history | controlled --only prefix |
| Live backend | Native → Ollama | Five prompts | 12.13 → 8.91 s, strict 4 → 1 of 4 | Different templates and fixed order | controlled --only backend --with-ollama |
