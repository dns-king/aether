# Reading a run

The default directory is `benchmarks/results/<UTC>-<UUID>/`. Each run creates a fresh directory after preflight. An invalid plan, missing model or unavailable server fails before generation.

| File | Contents |
|---|---|
| manifest.json | Schema version, run ID, times, status, model, build, Git snapshot where available, SHA-256 digests, planned order, seed, warm-up count and maximum budget |
| configuration.json | Effective settings including the local output path |
| workloads.json | Effective tasks with capped output limits, prompts and rules |
| environment.json | Hardware, OS, memory, compiler, application and backend versions |
| requests.jsonl | Actual sequence, warm-up flag, validation, success, response or error, raw nanoseconds, derived rates and resource endpoints |
| resource-samples.jsonl | Timestamped process and system samples joined by request UUID |
| admissions.jsonl | Pre-dispatch decisions by request UUID, including rejected requests |
| summary.json | Measured and warm-up counts, failure indices, grouped distributions and simultaneous working-set peaks. A null workload marks a category group. Do not add category and task counts together. |
| summary.md | Human-readable overview and task results |

An end timestamp indicates finalization. A stopped run can retain `running`, a pending entry and no summaries. Reconcile the pending UUID with completed rows before counting attempts. A pending entry indicates intent and cannot prove delivery. Retain partial files and inspect any truncated final line separately. A flush protects against process termination after the write, without guaranteeing power-loss durability. Fail-fast may produce `incomplete`. A finished plan with failures reports `completed_with_errors`.

In PowerShell, assign the run directory to `$dir` and check the input fingerprints.

```powershell
$m = Get-Content -Raw "$dir/manifest.json" | ConvertFrom-Json
if ((Get-FileHash "$dir/configuration.json").Hash -ne $m.configuration_sha256) { throw 'Configuration changed' }
if ((Get-FileHash "$dir/workloads.json").Hash -ne $m.workload_sha256) { throw 'Workloads changed' }
$rows = @(Get-Content "$dir/requests.jsonl" | ForEach-Object { $_ | ConvertFrom-Json })
$rows | Group-Object warmup,success
```

## Execution records

Schema 3 flushes each decision to `admissions.jsonl` before dispatch. Join on `request_id` to read terminal accounting from `record.execution` in `requests.jsonl`. An admitted decision alone cannot prove dispatch. Older schema 2 journals included terminal accounting and were written after execution. The selective experiment also journals decisions, numbered by inference request, with UUIDs under `inference.request_id` in its request rows.

Schema 3 retains earlier success and scoring fields. Read `manifest.steps` alongside `order`. Step limits and thread selections override base fixtures and settings. Warm-ups may be interleaved. The executable hash covers the running binary. The source hash covers sorted Git-listed tracked and unignored files under apps, configs, crates and fixtures plus Cargo.toml and Cargo.lock, each relative name followed by a zero byte and its binary SHA-256 digest. The checkout may have changed since compilation.

`record.execution` separates terminal state, transport, timing, partial text, memory decision and cumulative usage. A length stop counts as completed transport and is labeled truncated. With no stop reason, exact exhaustion is also flagged. Cancellation, timeout or rejection stops the plan. Rejections have no attempted request row. An initial sampling fault prevents admission and is reported in the manifest.

`summary.json` includes the final budget and condition distributions under `comparison`. These summaries can mix tasks or residency states. Check task groups and raw rows before comparing them. Resident pairs include both sequence indices, token counts and exact-text equality. Signed wall differences use B minus A in lexical condition order. Only equal-text pairs enter the order-specific delta summaries.

## Model identity

Check the manifest and both residency observations. An unavailable endpoint leaves residency uncertain. A conflicting digest means the installed and loaded models disagree. Current builds stop on a conflict, even with continuation enabled. Older builds may have returned success. This check covers both formats using `$m` and `$rows` above.

```powershell
$observations = foreach ($row in $rows) { $row.record.before; $row.record.after }
$errorsFound = @($observations | Where-Object { $_.observation_error })
$errorsFound | Group-Object observation_error
if ($m.stop_reason.kind -eq 'digest_conflict' -or ($errorsFound.observation_error -like 'loaded digest mismatch*')) {
    throw 'Model identity conflict. Exclude this run from comparisons.'
}
if ($m.status -ne 'completed') { throw 'Inspect the run status and stop_reason before comparison.' }
```

## Incomplete measurements

Digest conflicts and resource sampling errors produce a nonzero exit and `incomplete` status even on the last planned request. The manifest and summary carry `stop_reason` with the planned sequence, request ID, phase, kind and local diagnostic. In the `before` phase no chat was attempted, so the sequence has no request row. In the `after` phase the request is preserved.

- A digest conflict retains the expected and observed digests. Affected responses count as failed and keep raw metrics without contributing to timing distributions or correctness.
- A later sample failure appears in `record.resources.sampling_error`. A successful generation still counts as successful. Its incomplete sample series is excluded from memory summaries. A concurrent inference failure remains in `record.error`.

This recovery requires a writable request stream. If the whole output volume fails, even the manifest and error record may be unwritable. Inspect the last complete rows and pending marker before interpreting interrupted runs.

## Working-set peaks

The corrected summary records `sampled_peak_ollama_candidate_working_set_bytes` and `sampled_peak_aether_plus_candidates_bytes`. Divide by 1,048,576 for MiB. Each peak is the largest sum observed in a single snapshot across successful measured requests. The warning flag can also reflect warm-ups and failed calls. Missing fields in older reports do not imply zero usage. See the [Windows validation](../docs/results.md#independent-windows-check) before interpreting older runs.

Keep results private and outside source control, including any alternate output directory.

## Routing and execution experiments

These experiments use `<experiment>-<UUID>` directories with a separate schema. Each stores `manifest.json`, `configuration.json`, `environment.json`, `plan.json`, incremental `requests.jsonl` and a final `summary.json`. Plan and configuration fingerprints cover the saved JSON bytes. The manifest includes a router source hash. The environment snapshot precedes backend selection. Inspect `backend.json` for the matched model and version.

- Routing rows join the labelled plan by zero-based index. The confusion matrix uses expected intent first. The split counts list total cases, correct decisions, deterministic selections and incorrect deterministic selections in that order. Keep original and post-fix results separate.
- Overhead rows contain batch durations and iteration counts. Exclude warm-up rows. Summary values are nanoseconds per operation.
- Selective inference rows join the plan by sequence and task index. Inference diagnostics and sampled resources are null when no generation was required. `pairs.jsonl` records each finished pair, including condition order and signed selective minus direct wall time. The shared cumulative budget includes the warm-up. Group comparisons exclude it. Categories and dataset splits overlap the overall totals.

A crash may leave a running manifest and an unmatched row. Read only complete lines. Check the status, paired sequence and planned counts before using any reduction. Local plans contain prompts and expected answers. Raw rows may include generated text, resource information or errors. Keep them private.

## Retrieval artifacts

Each experiment gets its own directory. Retain `manifest.json` for status, source, executable, dependency and dataset identity, `configuration.json` and `environment.json` for settings and hardware, and `queries.json` for the evaluation order and labels. Check `requests.jsonl` by row type before counting queries. It also contains build or setup records. Compare the measurements with `summary.json` only for completed runs. Grounded runs include backend identity and admission records. Resource samples can miss transient peaks.

SQLite snapshots and generated corpus directories are local experimental inputs and outputs. Keep the entire run private by default. Paths, text, responses, hardware identifiers and diagnostics can be sensitive. Publish reviewed aggregate results separately. Logical FP32 vector bytes equal chunks times dimension times four. SQLite size also includes text, metadata and possible free pages. Process working set includes other allocations and mapped pages.

## Context and memory records

For these experiments `cases.json` includes synthetic evaluation labels. Use the manifest plan to identify the arms and expected count. Read `requests.jsonl` incrementally. Build records, warm-ups, frozen rankings and measured arms have distinct keys. Join ranking and arm records by zero-based query number. A ranking fingerprint covers ordered hit data within the identified index. A context fingerprint covers ordered paths in that corpus. The prompt hash covers the full serialized input. Verify the corpus and query fingerprints before comparing runs. Memory rows use synthetic IDs, scope and a snapshot fingerprint. Summaries refer to completed runs only.

Treat the entire output folder as private, including synthetic memory databases, model diagnostics and source paths. Preserve failures. Run directories use unique names. Filter by status before interpreting metrics.

## Verification studies

See [the protocol](../docs/benchmarking.md#verification-studies) and [measurements](../docs/results.md#structured-verification). The release experiments are `verification`, `citation-support`, `mutations`, `agent-overhead`, `verified-qa` and `recovery`. The last two require an installed local model. Use `replay --input` with an existing synthetic context benchmark directory for generation-free rechecking. Preserve original directories and keep logs private.

## In-process generation

Follow the [native build instructions](../docs/native-inference.md) and [controlled study guide](../docs/cpu-scheduling.md). Use `bench --experiment native-threads --dry-run` to inspect a plan. Keep local results, paths, configurations and raw model responses private.

## Context selection policies

The [policy evaluation guide](../docs/policy-evaluation.md) describes the policy subcommands. Each study writes a UUID directory with a manifest, summary on success and a record stream where applicable. Use new dataset and model paths. Keep generated databases, matrices, coefficients and raw QA responses local.
