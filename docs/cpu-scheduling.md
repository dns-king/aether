# CPU scheduling and cache studies

Use the [native build](native-inference.md). `--threads` controls generation and `--threads-batch` controls prompt evaluation. Omit both for backend defaults. Setting only one leaves the other at its library default. The process makes no affinity or power-plan changes. A configured thread count does not establish CPU placement. One prompt is active at a time. Batch size limits tokens per submission. Micro-batch size bounds physical work inside llama.cpp.

```powershell
& $a bench --experiment native-threads --dry-run
& $a bench --experiment native-context --dry-run
& $a bench --experiment native-batch --dry-run
& $a bench --experiment native-cache --dry-run
& $a bench --experiment backend-comparison --dry-run
```

Review each plan, then remove `--dry-run` to execute one study. Use `--set benchmark.measured_runs=2` to change repetitions. These fixed studies use greedy generation, reject on memory pressure and cap measured rounds at five. They preserve the source, lockfile and binary fingerprints where available, per-block model identity, execution order, raw records and a measured summary. They require local artifacts. They do not fetch weights.

| Study | Controls |
|---|---|
| Threads | Prompt/generation defaults (p0-g0), 4/4, 8/4, 8/8, 12/4, 12/8, 12/12. Prompt-heavy and length-capped counting cases. |
| Context | Same prompt at 1024, 2048 and 4096, prompt/generation 8/4. |
| Batch | Same prompt with 64, 128, 256 and 512 logical tokens at micro-batch 64, threads 8/4. |
| Cache | Paired exact outputs, including remapped evidence, a different system and changed scope. A mismatch stops the run. |
| Backend comparison | Five identical logical messages, 2048 context and four requested threads. Native and Ollama blocks run serially. For multiple repetitions native surrounds Ollama with a new warm-up on reload. |

Start comparison with sufficient free memory and no resident runner. For a newly launched runner use `--set inference.keep_alive_seconds=5` to permit natural expiry between blocks. No unload or stop request is issued. If the selected runner is still resident after 30 seconds the study stops. Native measurements omit external candidates from admission and working-set totals. Their process samples remain separately observable.

## Measurement boundaries

Native timing values use monotonic nanoseconds. The initialization object describes the loaded model and repeats for reference. Count it once per model lifetime. Backend wall includes context creation if needed, template formatting, tokenization, cache work, prompt evaluation, generation, synchronous consumers and internal snapshots. The first-sample and first-visible clocks start at engine delivery setup. HTTP first-byte fields remain absent. Decode rate divides continuing tokens by synchronized single-token evaluation time. Prompt rate divides newly evaluated tokens by prompt evaluation time. Generic generation rate includes EOG in samples. Native visible rates count tokens with nonempty byte pieces per generation or wall second. UTF-8 may span pieces. These intervals overlap.

For the tested model an F16 KV estimate is 4 bytes × layers × KV heads × head dimension × allocated tokens. The estimate excludes work buffers, allocator overhead and weights. Resident working set, virtual space, mapped file length and private commit are distinct quantities. Stage snapshots are point observations. A sampler can miss short peaks.

## Reuse boundaries

One experimental in-memory prefix is allowed per model and explicit `native.reuse_scope` with `native.prefix_cache=true`. Keep each scope unique to the session, project and memory snapshot. Never share a runtime across unrelated scopes. Changing scope clears state. System changes prevent reuse. Reuse ends at the first differing token and always leaves at least the final prompt token to evaluate. Continuations are removed. Failed mutations invalidate the context. There is no persistence or automatic reuse by similarity.

## Interpretation

Tier 1 requires verified equivalent weights, rendered inputs and execution controls. Tier 2 verifies weights with remaining execution differences. Tier 3 matches only a model class. Match a local file hash to the manifest's model layer independently. Ollama tags and manifest hashes alone cannot prove equivalence. Compare correctness, output hashes, token counts, cache state and residency before latency. Backend deltas include prompt formatting, caching, scheduling, kernels, instrumentation and sampling. They cannot isolate HTTP overhead.
