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
