# Reproducing a suite

Use the repository root in PowerShell. `suite` is a top-level command to preserve the original `bench` interface. The defaults still use Ollama for ordinary generation. The suite performs no downloads and changes no system settings.

## Smoke and offline

Use a release executable with locked dependencies already available offline. The smoke profile covers a subset of routes and verification cases plus one collections scenario. No model, server or embedding weights are needed.

```powershell
cargo build -p aether-cli --release --locked --offline
$a = ".\target\release\aether.exe"
$out = "benchmarks/results"
& $a suite list
& $a suite run --profile smoke --dry-run
$s1 = & $a suite run --profile smoke --output $out | ConvertFrom-Json
$s2 = & $a suite run --profile smoke --output $out | ConvertFrom-Json
& $a suite audit --run $s1.directory
& $a suite report --run $s1.directory
& $a suite compare --baseline $s1.directory --candidate $s2.directory
& $a suite run --profile offline --dry-run
```

An offline run without policy files can exercise fixed controls on the new corpus. Historical studies require the original `dataset` directory and frozen ridge artifact. To replay the measured policy, set `AETHER_STUDY_DATA` and `AETHER_STUDY_POLICY` to those local paths. For a new reproduction, use the [original dataset and training commands](policy-evaluation.md#local-reproduction) in a fresh directory. Training is separate from the suite. A recreated file may differ because revision metadata and selector source bytes matter. Never replace an archived model.

```powershell
$d = $env:AETHER_STUDY_DATA
$p = $env:AETHER_STUDY_POLICY
& $a policy inspect --artifact $p
& $a suite run --profile offline --dataset $d --artifact $p --only test
```

For the full retrieval comparison, prepare the [local MiniLM snapshot](retrieval.md) and set `AETHER_MINILM_DIR` to the directory containing its weights and tokenizer. With no embedding path, only lexical retrieval is scheduled. No adjacent VECTRA checkout is used.

```powershell
cargo build -p aether-cli --release --features semantic-search --locked --offline
$w = $env:AETHER_MINILM_DIR
$opts = @('--dataset',$d,'--artifact',$p,'--model-dir',$w,'--embedding-model','minilm')
& $a suite run --profile offline @opts --dry-run
$offline = & $a suite run --profile offline @opts | ConvertFrom-Json
& $a suite audit --run $offline.directory
& $a suite report --run $offline.directory
```

## Bounded live blocks

Follow the [native setup](native-inference.md). Set `AETHER_NATIVE_MODEL_PATH` to the compatible local Llama 3.2 3B Q4_K_M GGUF. The optional backend contrast additionally needs the matching installed Ollama model and the local service. Only `--with-ollama` enables this contrast. Check available RAM, avoid other heavy activity and run one block at a time. The suite uses memory rejection. The 8192 MiB process target and available physical memory are separate checks. A failed attempt remains in its own directory. Do not pool incomplete observations.

```powershell
cargo build -p aether-cli --release --features native-llama,semantic-search --locked --offline
& $a suite run --profile full @opts --with-ollama --dry-run
$live = @('--dataset',$d,'--artifact',$p,'--memory-policy','reject')
& $a suite run --profile controlled @live --with-ollama --dry-run
& $a suite run --profile controlled @live --only qa
& $a suite run --profile controlled @live --only selective
& $a suite run --profile controlled @live --only prefix
& $a suite run --profile controlled @live --only backend --with-ollama
```

Alternatively, `suite run --profile full @opts --with-ollama --memory-policy reject` schedules both phases. Do not run both routes for one study. The dry run reads configuration and checks file presence without inference. Content and service compatibility are checked at execution. Bounds include warm-ups. The four live blocks together allow 163 calls and 6,016 generated tokens in at most 1,800 seconds per invocation, subject to tighter user limits. The QA block is capped at 18 triples plus one warm-up. Ctrl+C requests cancellation. A killed process can leave a running manifest and a partial journal.

## What the artifacts mean

Each execution creates an exclusive UUID directory. The planned path from a dry run is illustrative since the actual run reserves a new UUID. `plan.json` captures ordered arms, query fingerprints, schedules, caps and requirements. `manifest.json` adds Git, executable, compiler, machine, asset identities, sampler results and completion states. Machine state and timings are separate from stable observation IDs. `records.jsonl` is flushed after each completed arm and question. Private per-backend logs include actual generation order, request limits, responses and counters. Prefix observations aggregate only after both passes. A failed block can have raw calls with no complete pair.

`audit` checks plan and journal hashes, trace integrity, fixture definitions, expected query and arm sets, ordering, uniqueness and completion, then recomputes statistics and checks the summary and Markdown. It needs neither weights nor a server. `compare` requires compatible plans, assets and identical observation IDs. It reports numeric changes for paired records, with nulls for undefined values. Use the same suite version to replay historical summaries. Integrity checks catch accidental inconsistencies and do not authenticate against malicious rewriting. Run directories may contain sensitive paths and generated answers. Keep them out of Git.
