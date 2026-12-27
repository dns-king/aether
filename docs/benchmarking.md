# Measuring direct inference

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

Backend integer nanoseconds remain in each response. Divide by 1,000,000,000 to obtain seconds. The client timer uses Instant from sending the prepared request through reading and parsing the JSON body. It excludes preparation, typed conversion, model discovery, residency checks, sampler startup and report writing. Attempt time encloses the entire generate call, including failures. Neither timer covers a complete multi-agent workflow.

- Prompt rate = prompt_eval_count / prompt_eval_duration_seconds.
- Generation rate = eval_count / eval_duration_seconds.
- End-to-end generated rate = eval_count / client_seconds.
- Total reported tokens = prompt_eval_count + eval_count.
- Signed timing difference = client_seconds − backend_seconds. The boundaries differ and this does not isolate network overhead.
- Undefined values are null. No time to first token can be derived.

A successful infrastructure result needs a valid response for the selected model with done true and no observed digest conflict. A length stop can exhaust the budget and still be a completed API call. Inspect done_reason. Failures and partial responses are retained. No retries or outlier removal. Infrastructure success divides successes by attempts. Correctness divides passing checks by successful checked responses. Exact comparisons trim surrounding whitespace. JSON checks compare the parsed value including field names, types and values. Unchecked answers have no score.

Each group reports the number of available successful observations per metric, min, max, mean, median, sample standard deviation with denominator n−1, P90 and P95. Sort ascending, then interpolate linearly between adjacent zero-based ranks around p(n−1). Empty distributions are null. One observation has undefined sample deviation. Tail estimates below 100 observations are flagged as unstable. Three repetitions are exploratory. Mean generation rate weights each eligible request equally. Aggregate rate divides the sum of counts by the sum of durations for pairs with both values and positive duration.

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
