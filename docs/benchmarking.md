# Measuring direct inference

For matched experiments across components, start with the [suite commands](reproducibility.md). The [protocol](experimental-methodology.md) defines pairing, warm-ups, denominators and uncertainty. The [results table](results.md#matched-experiments) links the measured comparisons to their controls. The individual benchmark commands below remain available.

The [target laptop results](results.md) document the measured profiles and the independent Windows memory check. The procedure below describes how to collect another run.

Use a release build on the target laptop. Record power mode, mains status, background activity and other Ollama users alongside the run. Avoid swapping weights, changing server settings or running another benchmark during a condition. Record the build revision separately if running outside the checkout. Git metadata describes the checkout at execution, which may differ from the binary. Rebuild before collecting results.

## Design

Select one installed model and verify its digest across comparisons. Start with the [README commands](../README.md). Default context is 2048, temperature 0, seed 42, zero GPU layers requested via `num_gpu=0`, backend-selected threads, timeout 180 seconds. After each run, [check residency diagnostics](../benchmarks/README.md#model-identity) for a conflicting digest.

| Profile | Inputs | Warm-up | Measured | Output cap |
|---|---|---:|---:|---|
| smoke | First three short tasks | 1 | 3 | 64 |
| baseline | All 12 self-contained tasks | 1 | 36 | 64 or 128 |
| historical | Three original prompts | 1 | 9 | 128 by default, up to 1024 explicitly |

Warm-ups cycle from the first task. Zero-based measured repetition r starts at (seed + r) modulo task count and wraps once. This rotation varies order without assuming independent samples. Inspect the plan and actual rows. The lower of the task and configuration limits applies. The limit must fit inside the context. The runtime has no tokenizer to guarantee that prompt plus template plus completion fits. Inspect long-context responses for truncation. Short, medium and long describe fixture groups, not measured token counts. No code is executed.

Check the pre-request snapshot for a matching tag or digest. Resident indicates a possible warm request, unloaded indicates a possible model load, and unknown reflects unavailable residency information. A confirmed digest conflict stops the run. These snapshots cannot establish OS cache state. Do not force unloads or flush caches. Repeated inputs can reuse prefix evaluation. The reported prompt count may cover only newly evaluated tokens. A smaller count does not establish a faster processor. Do not pool cold and resident observations.

## Metrics and statistics

Backend integer nanoseconds remain in each response. Divide by 1,000,000,000 to obtain seconds. The non-streaming client timer uses Instant from sending the prepared request through reading and parsing the JSON body. It excludes preparation, typed conversion, model discovery, residency checks, sampler startup and report writing. Attempt time encloses the entire generate call, including failures. Neither timer covers a complete multi-agent workflow.

- Prompt rate = prompt_eval_count / prompt_eval_duration_seconds.
- Generation rate = eval_count / eval_duration_seconds.
- End-to-end generated rate = eval_count / client_seconds.
- Total reported tokens = prompt_eval_count + eval_count.
- Signed timing difference = client_seconds − backend_seconds. The boundaries differ and this does not isolate network overhead.
- Undefined values are null. Non-streaming responses provide no first-visible measurement.

A successful infrastructure result needs a valid response for the selected model with done true and no observed digest conflict. A length stop can exhaust the budget and still be a completed API call. Inspect done_reason. Failures and partial responses are retained. No retries or outlier removal. Infrastructure success divides successes by attempts. Correctness divides passing checks by successful checked responses. Exact comparisons trim surrounding whitespace. JSON checks compare the parsed value including field names, types and values. Unchecked answers have no score.

Each group reports the number of available successful observations per metric, min, max, mean, median, sample standard deviation with denominator n−1, P90 and P95. Sort ascending, then interpolate linearly between adjacent zero-based ranks around p(n−1). Empty distributions are null. One observation has undefined sample deviation. Tail estimates below 100 observations are flagged as unstable. Three repetitions are exploratory. Mean generation rate weights each eligible request equally. Aggregate rate divides the sum of counts by the sum of durations for pairs with both values and positive duration.

## Controlled comparisons

Use `aether bench --experiment NAME --dry-run` to inspect a bounded plan. Remove the final flag to execute it in release mode. Leave benchmark counts at their defaults. Each comparison requires a digest and uses original prompts and validators, fixed sampling settings and context, and an in-memory consumer without terminal rendering.

| Name | Workloads | Conditions and order | Warm-ups | Measured |
|---|---|---|---:|---:|
| streaming | capital, boxes, record, ledger-north | Same task twice, alternating which mode goes first by task and round | 2 | 24 |
| threads | ticket, ledger-south, sum | Default, 2, 4, 6, 8, 12 requested threads, then reversed and mixed orders with seed offset | 18 | 54 |
| output-budget | ticket, boxes, inventory, record | Three cyclic orders of 64, 128 and 256 tokens per task | 3 | 36 |

The streaming and output comparisons warm each condition once on the first task. The thread comparison warms each four-call block on ticket. Inspect runner PIDs and load durations across each boundary, including repeated conditions. A matching tag can conceal a reload. Thread requests alone cannot prove backend configuration or actual parallelism.

Output-budget uses a 256-token plan ceiling when unspecified and replaces fixture caps for this experiment only. A lower explicit ceiling fails planning. Compare length stops, strict passes, emitted tokens and latency within each task. Extra text can still fail the original validator.

### Streaming timing

Offsets use a monotonic clock in nanoseconds. T0 immediately precedes dispatch. T1 is the first non-empty body read, T2 the first validated record, T3 and T4 the first and last non-empty assistant deltas ready for the callback, T5 the validated terminal record including any final delta, and T6 the return from backend processing. Streaming client wall time includes framing, parsing and inline content delivery. T6 excludes the post-call residency probe and reporting. Event elapsed times start at request entry. Admission overhead includes the pre-call residency probe and policy evaluation after the resource snapshot.

Use T3 minus T0 as the client-observed first-visible proxy. Headers, metadata, thinking and empty content do not qualify. T4 minus T3 measures delivery span, zero for one event and unavailable for no content. Maximum gap measures intervals between content events. Counts and gaps cannot locate individual model tokens. Token rates use backend counts and durations.

Group by workload, condition and residency. Check exact response equality and token counts within same-round resident pairs. The paired wall difference includes backend variability and prompt caching. It cannot isolate decoder overhead. Inspect each ordering separately. Three observations per task and condition support descriptive comparisons only.

## Resource interpretation

Samples use sysinfo with a nominal 250 ms wait plus collection time. Initial and final samples bracket the call. CPU percentages are unavailable until a valid refresh interval has elapsed. New processes need a prior observation. Process CPU can exceed 100% across logical processors. System CPU is normalized across the machine. Sampling adds work and may miss short spikes.

On Windows, working set is resident bytes. The sysinfo virtual memory field reflects private committed bytes, which can include nonresident memory. Available physical memory is a system counter. The sampler records process names and parent PIDs. It recognizes the Ollama server and legacy ollama_llama_server by name. A generic llama-server runner qualifies only with a live direct Ollama parent whose start time is no later than the runner's. Windows .exe suffixes and case variations are supported. A missing parent excludes the generic runner. Attribution remains partial because the process tree cannot identify which model or client owns each page. The two peak fields in summary.json report maximum simultaneous candidate working sets, with and without AETHER, over successful measured requests. Missing candidates yield null. Each PID is counted once per sample. Runners can be missing, shared pages can appear in multiple working sets and unrelated sessions can contribute. Per-PID peaks may occur at different times. Never sum those peaks as physical usage. Budget warnings distinguish AETHER alone from a simultaneous candidate sum. The 8192 MiB target is advisory. Inspect post-request VRAM bytes and warnings. Zero or absent VRAM is insufficient to attest CPU-only execution.

## Optional historical comparison

The [reference checkout](https://github.com/dns-king/multi_agent_local_ai_system/tree/4cd2f85e7949114298331c59e1f6967e945192e2) schedules dependent steps sequentially, rebuilds prompts for follow-ups and can retry. Retrieval combines document search with scoring and sorting stored vectors. Long-lived storage can change later runs. Planning and tool-related calls are not fully represented by final step token totals. The evaluation uses completed-step fractions and verification keywords as proxies. Do not use them as accuracy or hallucination measurements.

Use the same local tag and digest for all conditions. Skip comparisons if the historical weights are absent. Capture raw responses and timings, condition order, residency and resource state. Run separate blocks. Use one pass in original order first (seed 42 modulo 3 is zero). Repeat whole blocks to study variability.

**A. Original workflow.** Only inside a disposable isolated VM with no host mounts, secrets or external network, provision Python 3.11+, the exact checkout, compatible dependencies and a guest-local Ollama with the same weights. Use a prepared offline wheelhouse. Run from the unchanged repository root in the guest. Restore the same clean guest snapshot between blocks. Do not run the original tool-enabled workflow on the host.

```powershell
if ((git rev-parse HEAD) -ne '4cd2f85e7949114298331c59e1f6967e945192e2') { throw 'Wrong checkout' }
python -m pip install --no-index --find-links C:\wheelhouse fastapi httpx pydantic python-multipart 'uvicorn[standard]'
python -m pip freeze > ..\reference-dependencies.txt
$env:OLLAMA_BASE_URL = 'http://127.0.0.1:11434'
$env:OLLAMA_MODEL = 'llama3.2:3b'
$env:OLLAMA_TIMEOUT_SECONDS = '90'
python -m scripts.benchmark --runs 3 --output-dir ..\reference-results
```

The reference chat client creates a fresh HTTP client per call, uses 8192 context and 1024 output, with 0.2 for base agents and 0.1 for planning, retrieval and follow-ups. It can supply structured instructions and JSON mode. It does not pin CPU layers or seed. Verify guest CPU constraints separately. The reference reports workflow latency. If virtualized, run controls in the same guest and separately label native measurements.

**B. Direct HTTP.** In a clean PowerShell 7 session in the AETHER checkout with no AETHER overrides, first verify the local model with doctor. Use a reused HTTP client, a prepared UTF-8 body per request and a stopwatch through JSON parsing. Save the raw response alongside the elapsed time. This is an independent client control. Compare backend durations separately because PowerShell parsing and Rust parsing differ.

```powershell
$a = '.\target\release\aether.exe'
$model = 'llama3.2:3b'
& $a doctor --model $model
if ($LASTEXITCODE) { throw 'Local historical model required' }
$dir = New-Item -ItemType Directory -Path ("benchmarks/results/http-" + [guid]::NewGuid())
$handler = [Net.Http.HttpClientHandler]::new()
$handler.UseProxy = $false
$handler.AllowAutoRedirect = $false
$client = [Net.Http.HttpClient]::new($handler)
$client.Timeout = [TimeSpan]::FromSeconds(90)
$root = 'http://127.0.0.1:11434/api'
try {
  $client.GetStringAsync("$root/tags").Result | Set-Content "$dir/tags.json"
  $client.GetStringAsync("$root/version").Result | Set-Content "$dir/version.json"
  foreach ($task in (Get-Content -Raw fixtures/workloads/historical.json | ConvertFrom-Json)) {
    $body = @{model=$model;stream=$false;messages=@(@{role='user';content=$task.prompt})
      options=@{num_ctx=8192;num_predict=1024;temperature=0.2;seed=42;num_gpu=0}}
    $data = [Net.Http.StringContent]::new(($body | ConvertTo-Json -Depth 6 -Compress),[Text.Encoding]::UTF8,'application/json')
    $row = @{id=$task.id;request=$body;before=$client.GetStringAsync("$root/ps").Result;utc=[DateTime]::UtcNow}
    $timer = [Diagnostics.Stopwatch]::StartNew()
    try {
      $res = $client.PostAsync("$root/chat",$data).GetAwaiter().GetResult()
      $row.status = [int]$res.StatusCode
      $row.raw = $res.Content.ReadAsStringAsync().GetAwaiter().GetResult()
      $null = $row.raw | ConvertFrom-Json -ErrorAction Stop
    } catch { $row.error = $_.Exception.Message }
    finally {
      $timer.Stop()
      $row.seconds = $timer.Elapsed.TotalSeconds
      $row | ConvertTo-Json -Depth 8 -Compress | Add-Content "$dir/http.jsonl"
      $data.Dispose()
    }
  }
} finally { $client.Dispose() }
```

**C and D. AETHER direct.** Run each independently after checking B. Match the base-agent temperature for C. To study 0.1, change both B and C in a separate block. The three prompts are unmodified user messages without agent instructions or tools. Treat repository answers as ungrounded.

```powershell
& $a bench --profile historical --model $model --context 8192 --max-tokens 1024 --temperature 0.2 --timeout 90 --seed 42 --warmups 0 --runs 1
& $a bench --profile historical --model $model --context 2048 --max-tokens 128 --temperature 0 --timeout 180 --seed 42 --warmups 0 --runs 1
```

A versus B characterizes the additional workflow, including changed prompts, tools and call counts. B versus C probes client differences for matched payloads. C versus D changes several settings together. None establishes a Rust language speedup. These procedures have no measured historical results here.

## Selective inference

Build in release mode. Use the same local model throughout the comparison. Each invocation creates a separate, ignored result directory. The first two experiments need no model or server.

```powershell
& $a bench --experiment routing
& $a bench --experiment overhead
& $a bench --experiment selective-inference --dry-run
& $a bench --experiment selective-inference --memory-policy reject
```

### Classification and tool correctness

The [development examples](../fixtures/routing/development-v1.json) and [versioned evaluation set](../fixtures/routing/held-out-v1.json) have distinct inputs. Each case records the expected intent, allowed policies, input form and optional expected deterministic answer. The execution crate sees only request content and constraints. The harness records the rule, decision, evaluation label, routing time and separately checked output. It never dispatches an actual model call. Any repeated evaluation after inspecting failures is a regression check. A new generalization claim requires a new test set frozen independently of rule changes.

All cases, including ambiguous, invalid and unsupported requests, enter the classification denominators. A true deterministic selection requires the correct intent and an allowed deterministic policy. Precision divides these by all deterministic selections. Recall divides by cases allowing deterministic execution. Coverage divides selections by total cases. Unnecessary inference counts deterministic reference cases for which the selected policy would call a model. Numeric reference values compare numerically for this evaluation. The matched text comparison below keeps strict text and JSON checks.

### Deterministic overhead

The binary uses black-boxed inputs or outputs and repeated in-process batches of 1000 calls. Each timed operation uses 15 batches after a warm-up. Topological execution uses a separate series after the full routed batches, subtracting validation from instrumented graph duration. This includes status bookkeeping, input and output checks and tool work. Report batch-average nanoseconds per operation and their median. Sub-tick averages are estimates across many operations. Process startup and artifact writes are excluded. Prepared extraction and map lookup use tiny inputs. Full routing includes parsing. These measurements cannot predict costs for arbitrarily large graphs.

### Matched comparison

One direct model warm-up precedes three measured rounds. The 12 [baseline tasks](../fixtures/workloads/baseline.json) retain their exact prompts, validators and caps. A [separate natural-language set](../fixtures/workloads/selective-v1.json) adds seven prompts, including explicit field operations, an explanation and a hybrid task. No structured task files enter this comparison. Each round rotates task order using the seed and flips which condition runs first for each task. There are 57 pairs. Three repetitions cannot balance both orders within every task.

Both conditions start with the same original text. Direct always sends it to the model. Selective includes routing, planning, validation, execution and answer assembly. Fallback sends the unchanged prompt. Hybrid sends the computed facts to one explanation call. The benchmark discovers the common model once, then shares a sequential inference engine and session budget. Every generation includes admission checks, resource sampling setup and residency observations. Deterministic paths skip these costs. The wall timer begins before dispatch or routing and ends when an answer or failure is available. Scoring, pair aggregation, artifact writes and one-time discovery are excluded. Reported timing therefore measures the local runtime path, including the overhead of monitoring an inference call.

Use the sum of paired wall times for each mode. Speedup divides direct time by selective time. Relative time, call and token reductions each equal one minus the selective total divided by the direct total. Missing token usage and zero denominators yield null where relevant. Strict accuracy differences use selective minus direct passing fractions in percentage points. Length stops retain the original strict scoring rules and are counted separately from normal completion. Unchecked tasks have no correctness score. A rejected or failed call stops the comparison and leaves an incomplete run. Inspect the overall, category and baseline versus additional workload results separately. A faster wrong answer still counts as wrong.

Check the original inputs, call counts, residency and response lengths before drawing conclusions. Adjacent calls can reuse work. The smaller workload deliberately includes supported grammar. Its coverage cannot be extrapolated to open-ended requests. Timings do not establish a universally faster policy.

## Local retrieval experiments

Follow the [offline build guide](retrieval.md) first. With the semantic release executable in `$a` and the local MiniLM directory in `$mini`, use a fresh PowerShell session for the gated integration test and experiments.

```powershell
$env:AETHER_TEST_MODEL = $mini
$env:AETHER_TEST_KIND = 'minilm'
cargo test -p aether-retrieval --release --all-features --locked --offline real_embeddings -- --ignored --nocapture
& $a bench --experiment retrieval --model-dir $mini --memory-policy reject
& $a bench --experiment incremental --model-dir $mini --memory-policy reject
& $a bench --experiment retrieval-scaling --model-dir $mini --memory-policy reject
& $a bench --experiment grounded-qa --model-dir $mini --model llama3.2:3b --max-tokens 48 --memory-policy reject
```

Only the final command needs the local chat model. Omit the model directory for a lexical-only ranking run. For optional multilingual retrieval, set `$e5` to the local checkpoint directory and run `& $a bench --experiment multilingual --embedding-model e5 --model-dir $e5 --memory-policy reject`. Test this checkpoint separately using the same gated test with `AETHER_TEST_KIND=e5` and the corresponding directory.

The [versioned fixtures](../fixtures/retrieval/v1) use synthetic station records. Development and held-out questions have disjoint positive documents. Keep the held-out labels fixed. The four ranking arms rotate by query. Evaluate the first occurrence of each path within the top 20 chunk candidates before evidence selection. Average per-query recall (hits divided by relevant documents), precision at five (hits divided by five), reciprocal rank (zero on a miss), and binary nDCG at five (sum of relevant 1/log2(rank+1) divided by the ideal sum). Exclude empty truth sets from those means and report nonempty returns separately. Time ranking on a resident index.

Incremental runs build, rescan, change every document in the first tenth by sorted path, insert one file and remove it. Scaling generates fresh short documents at each size. Separate initialization, reopening and the first query from 30 distinct warm searches including selection and verification. The first query is cold only with respect to that reopened index. The OS cache is uncontrolled.

QA rotates direct, BM25, hybrid and oracle conditions. Oracle receives labelled passages and is a diagnostic control. Direct gets the question without source labels. Grounded arms share a prompt and evidence budget. Empty evidence yields UNKNOWN without a call. A completed answer must match the expected string after trimming and removing recognized references. Abstention requires bare UNKNOWN. The unsupported proxy counts incorrect non-abstentions, including formatting errors. Report evidence hits, errors after hits, citation validity, presence and relevant-source matches separately. None proves semantic support. Times exclude setup and include local prompt preparation in retrieval. Token counts come from the backend.

## Context and memory studies

Build the release CLI and set `$a` and `$mini` as in the [retrieval guide](retrieval.md). Run from the repository root. The following PowerShell loop displays each plan before execution. Use only the dry-run invocation to inspect plans without executing. The local chat model and historical settings must match the recorded digest for width and compactness.

```powershell
foreach ($study in 'context-selection','context-width','distractors','evidence-order','optimizer-qa','selective-memory','prompt-compactness') {
    $options = @('bench','--experiment',$study,'--max-tokens','48','--memory-policy','reject')
    if ($study -notin @('distractors','evidence-order','selective-memory')) {
        $options += @('--model-dir',$mini)
    }
    & $a @options --dry-run
    if ($LASTEXITCODE) { throw 'Check the plan' }
    & $a @options
    if ($LASTEXITCODE) { throw 'Preserve and inspect the incomplete run' }
}
```

Use CPU generation with temperature zero, seed 42, context 2048 and an output cap of 48. The width study freezes one hybrid ranking per historical question and varies only its prefix. Oracle instead receives known relevant documents and skips empty evidence. The compactness study keeps the five selected passages fixed. The two controlled studies use [independent synthetic compositions](../fixtures/context/v1/controlled.json) with one designated answer. Distractor prefixes keep the target first. The position study reorders the same five items. An explicit contradiction can make abstention reasonable even though the keyed target remains fixed. These studies measure sensitivity under control of the experimenter.

The [selection fixture](../fixtures/context/v1/selection.json) separates two development families and eight held-out families. Each has eight cases. The order, reciprocal rank transformation, λ = 0.7 and adaptive gain floor 0.12 are preset. No fitting uses held-out answers. Compare all eight policies without generation first. Report both any-hit and complete-set coverage for multi-source cases. Exact duplicate passages have equivalent source labels. Conflict cases require both competing facts for evidence coverage and UNKNOWN for strict answer scoring. Limited cases impose a 160-byte raw evidence cap. The grounded subset uses the first two held-out families with legacy, one passage, three passages and adaptive selection. The memory study uses only disposable synthetic records, no language generation and no personal database.

Arms rotate by question. Each generative study has one excluded warm-up. Wall time measures selection through completion after the frozen ranking. Ranking and initialization are separate. Count a strict answer only after completion, trimming and removing recognized citations. Track bare UNKNOWN separately from cited or punctuated variants. Deterministic skips have no backend timing. Evidence recall and precision divide distinct relevant hits by required and selected counts respectively. Undefined ratios remain unavailable. Redundancy counts repeated equivalent sources. DP storage describes the allocated cell array only. Compare sums using one minus the ratio to baseline and accuracy differences in percentage points. Pair by question. Shared templates, few families and one pass per condition limit uncertainty estimates.

## Verification studies

Use locked release binaries. Keep output directories private, including recovered candidates and partial rows. Experiments write separate UUID directories. Dry runs require no model. The following example assumes an existing compatible local MiniLM directory in `$mini` and an existing optimizer QA result directory in `$saved`.

```powershell
cargo build -p aether-cli --release --locked --offline --features semantic-search
$a = '.\target\release\aether.exe'
foreach ($study in 'verification','citation-support','mutations','agent-overhead') {
    & $a bench --experiment $study --memory-policy reject
}
& $a replay --input $saved
foreach ($study in 'verified-qa','recovery') {
    $options = @('bench','--experiment',$study,'--max-tokens','48','--memory-policy','reject')
    if ($study -eq 'verified-qa') { $options += @('--model-dir',$mini) }
    & $a @options --dry-run
    & $a @options
}
```

The versioned [structured dataset](../fixtures/verification/v1.json) contains two development and five held-out entity families with 30 variations per family. Labels are benchmark-only. The same underlying candidates support both verification and citation comparisons. Mutation testing selects pre-authored invalid changes plus supported controls. Report each split separately. Variations share templates. A citation-only baseline requires an existing covered label. The second policy checks complete, well-formatted claims against cited evidence. The last checks conflicting applicable evidence across all selected records and requires verified references. These nested policies have different acceptance criteria.

Precision divides correct positives by predicted positives. Recall divides correct positives by labelled positives. Macro F1 averages class F1 over represented classes. False acceptance divides incorrect acceptances by cases labelled other than Supported, including invalid contracts. False rejection divides rejected positives by labelled positives. Decision coverage counts terminal Supported or Contradicted outcomes over all cases, including abstentions and unextractable responses. Mutation detection counts rejected invalid changes over eligible invalid changes. Undefined ratios are null.

The overhead study rotates direct primitives, ordinary graph and checked graph for five warm-ups then 100 observations per workload in one process. Direct primitives omit routing and JSON assembly. The retrieval control uses the search graph. The evidence workload additionally checks a supplied candidate. Differences of medians include wrapper work. Relative overhead divides the difference by the ordinary graph median. No allocation counter is installed.

Replay reconstructs historical context-width, prompt-compactness or optimizer-qa prompts from frozen fixtures and source paths, checks prompt hashes and original strict scores, then separately scores verification and projection. Live QA uses historical questions with top-five retrieval and one initial candidate. The stages score the original after recognized label removal, deterministic verification, optional projection, one evidence step and an eligible second generation. An answer withheld by the verifier scores as UNKNOWN. Answer coverage divides substantive results by requests. Selective risk divides wrong substantive answers by substantive answers. Abstention rates use unsupported and answerable questions as separate denominators. Compare answer transitions within the same query. Net recovery is gains minus losses.

The [recovery controls](../fixtures/verification/recovery.json) inject a fixed first answer and use actual lexical ranking. Only an eligible retry calls the model after warm-up. Graph counters include the injected stage. Use the recorded real call count for inference accounting. The original time estimate sums routing, construction, validation and nodes before the grounded check. Intermediate comparisons add replay checks and expansion to this estimate. Only the final total is an observed full request duration. Added time includes graph bookkeeping. Do not interpret arm estimates as independent timing trials. Reported evidence growth measures serialized prompt bytes. All model studies exclude startup and one warm-up from request totals.

## Native measurements

See [native inference](native-inference.md) for setup and [CPU scheduling](cpu-scheduling.md) for study controls, comparison tiers, residency and metric denominators. Native smoke and baseline use the existing workload files and validators. A native prompt count measures newly evaluated tokens. See the native timing extension for the complete input length and reused prefix.

## Context selection policies

See the [offline policy study](policy-evaluation.md) for release commands, synthetic splits, candidate replay, validation-only model selection, paired comparisons and the separately gated local QA experiment.
