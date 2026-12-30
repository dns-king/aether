# Bounded specialized agents

An agent is a role assigned to a typed operation in the existing sequential graph. The router chooses a fixed template. No model creates plans. There are no conversations between agents, autonomous background processes or agent-specific models.

```powershell
$a = '.\target\release\aether.exe'
& $a agents list --json
& $a agents inspect verification
& $a run --verified --trace --json 'Calculate (32 * 12) - 36'
& $a verify --input fixtures/verification/example.json --json
& $a ask --index manuals --verify --trace --json 'Which port does Station A use?'
& $a ask --index manuals --verify --recovery evidence 'What is the service interval of Aven relay T10?'
& $a ask --index manuals --verify --allow-regeneration 'What is the port of Station A?'
```

## Responsibilities

| Role | Consumes and produces | Authority |
|---|---|---|
| Coordinator | Request to plan and terminal result | Route, validate, dispatch and assemble |
| Retrieval | Selected index to bounded ranking | Existing lexical, identifier and compatible dense components and fusion |
| Context | Ranking and eligible memory to supplied evidence | Existing policies, fitting and one optional expansion |
| Computation | Prepared tool to typed value | Arithmetic, statistics, field operations and lookup |
| Reasoning | Supplied prompt to untrusted candidate | Only role with access to generation |
| Verification | Candidate and supplied evidence or deterministic value to report | Grammar, source bindings, comparison and disposition |
| Memory | Explicit scope to eligible records | Existing reference checks and lookup only |

The operation enum fixes ownership. Verified graphs must equal the coordinator template and pass the existing dependency, type, depth, edge, operation, call, token and byte checks. The executor holds typed rankings, selections, memory lookups and verification reports alongside the graph's bounded JSON slots. A request ID plus node ID identifies each artifact. Input node IDs identify its parents. The machine output records role counts, duration, status and calls. The grounded output includes model and prompt metadata, a ranking fingerprint, source versions, initial answer and verification. Keep outputs private. Ordinary agent records omit text. Durations inside graph steps are nested, so do not add graph wall time to individual operations.

## Execution

Ordinary routing and search retain their historical templates. Verified computation adds an independent check when available. Integer arithmetic replays the validated postfix operands with checked integer operations and exact division. Non-integral operations remain unverified. Statistics check sum, count, extrema, middle values or two-pass squared deviations as applicable. The full summary contract is currently structural only. Field tasks compare keys and values with source fields. Hybrid checks cover the computed result only. Direct prose receives no factual endorsement.

Verified grounded requests use one rank operation and the original context selector. Verification runs after generation. The unrolled recovery template fits the default depth of eight without memory. Each generation uses the same deadline, cancellation signal, engine and session limits. The default permits one generation. Explicit regeneration reserves two calls and two output allowances up front. A stricter configured budget rejects the plan before dispatch. A skipped regeneration node consumes no language call. Streamed text remains unverified until completion.

## Recovery limits

The default performs no recovery. Add `--project-answer` for the identifier projection described in [verification](verification.md). The evidence option checks omitted applicable assertions, even when looking for a possible contradiction to an accepted answer. It may append one ranked passage within the same source, overlap, byte and prompt constraints. It preserves existing labels and avoids reranking. A single new passage cannot rule out additional contradictions. Deterministic extraction may independently reconstruct a source value after a failed claim. A recovery report retains the original decision and evidence hashes. Ambiguous sources have no ranking-based winner.

Regeneration additionally allows one retry after a changed relevant context if deterministic recovery did not resolve the request. Equal candidate text is recorded as repeated. Failed or incomplete attempts cannot certify a result. Recovery is disabled for scoped memory prompts. Persistence remains confined to explicit [memory management](memory.md).

## Native reasoning

Select `--backend native` and supply a [compatible model](native-inference.md). Hybrid retrieval also needs the independent semantic-search feature and local embedding weights. Only reasoning invokes generation. The same engine charges a permitted retry to the existing call and token budget. Generation backend selection leaves the index format and verification rules unchanged.

## Context selection policies

[Policy prediction](policy-learning.md) runs inside SelectEvidence. It cannot create nodes, schedule recovery, authorize memory or change agent capabilities. The graph trace separates shadow advice from the executed selection.
