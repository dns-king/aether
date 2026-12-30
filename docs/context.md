# Context selection

Without extra flags, search and grounded QA keep their historical behaviour. Selection operates on the current query and a bounded prefix of the ranked chunks. Use a named index built with the [retrieval guide](retrieval.md). These PowerShell examples assume a release executable in `$a`.

```powershell
& $a context inspect --index notes --context-policy top-k --top-k 1 'How does admission work?'
& $a context compare --index notes 'How does admission work?'
& $a ask --index notes --context-policy mmr --order source --trace --json 'How does admission work?'
& $a ask --index notes --context-policy adaptive --template compact-v1 'How does admission work?'
```

Inspection and comparison return JSON without language generation. Comparison reuses one ranking for all six policies, including a single query embedding for dense modes. Add `--mode hybrid --model-dir $mini` for a compatible semantic index. Plain lexical selection needs neither model weights nor a server. When explicit selection settings are supplied, search also applies a grounded prompt budget. The `context` field in JSON answers describes decisions, timings and cost. Inspection reports map citation labels to chunk IDs without copying document text. The answer itself may contain private text.

Use `--context-settings options.json` for partial overrides. Explicit policy, order and template flags take precedence. Retrieval limits including `top_k` still come from `--limits` or `--top-k`.

```json
{
  "policy": "mmr",
  "lambda": 0.7,
  "minimum_gain": 0.12,
  "require_overlap": false,
  "template": "historical-v1",
  "order": "descending",
  "seed": 42,
  "memory_count": 3,
  "memory_bytes": 2048
}
```

## Selection

Candidate utility is reciprocal one-based rank. This keeps component scores on their own scales. Equal original scores follow the ranking's stable tie order. A single candidate has utility one. Missing components and negative cosine scores receive no special bonus. Non-finite scores fail validation. Utility has no probability interpretation. Ties in selection favour the earlier candidate.

| Policy | Decision rule |
|---|---|
| `legacy` | Use the original selector and historical prompt fitting with default settings. |
| `top-k` | Walk rank order and skip candidates that cannot fit. Supports one, two, three, five and other bounded counts. |
| `cost` | Prioritize utility divided by positive JSON pair byte cost, including a label and separator. Short passages can outrank long ones. |
| `mmr` | Maximize λ times utility minus (1 − λ) times greatest similarity to any selected item. The first penalty is zero. |
| `knapsack` | Maximize total additive utility under integer byte and count limits by descending-count 0/1 dynamic programming. |
| `adaptive` | Maximize utility times (1 − greatest similarity). After the first choice stop when the best available gain falls below `minimum_gain`. |

The new selectors exclude normalized whitespace duplicates, overlapping source spans and excess chunks per document. They keep original identities and component rankings in the decision report. Normalization preserves punctuation, case, values and negation. Similarity is a soft penalty. It cannot establish agreement. Compatible resident vectors use dot products clipped to [0,1]. Lexical fallback uses the size of the token-set intersection divided by the union size, with zero for an empty union. No new passage embeddings are generated.

For N candidates, K selected passages and dimension D, incremental dense similarity costs O(NKD). Candidate scans also check selected source counts. Lexical overlap uses ordered sets. The DP takes O(NKB) time and O(KB) states for integer capacity B. Each state stores a utility and a 64-bit mask. Limits are 64 candidates, 16 selections and 8192 capacity units, at most 2,228,496 bytes of DP cells. Larger problems use the cost policy and record the fallback. Each item is charged the serialized pair with a one-digit label and a separator, with capacity capped at the smaller of raw evidence bytes and available prompt bytes. This is an additive surrogate. Source caps, duplicates, overlap and exact label widths are enforced separately. Post-filtering can leave slack. The DP has no pairwise diversity objective.

After selection, order by descending or ascending relevance, by source path and offset, or by a seeded SHA-256 ordering of chunk IDs (`shuffle`). Labels are reassigned and verified. Selection order and presentation order can differ.

## Cost and abstention

Reserve the requested output tokens and 128 chat framing tokens from model capacity. Limit remaining input by the graph input byte cap. Use one byte per estimated token and subtract the full empty-evidence prompt, including the complete question and instructions. Count UTF-8 bytes for evidence, memory, labels and serialization overhead. Recheck the final serialized prompt including escapes. Never truncate the question. If the question and template leave no room, fail explicitly. Embedding token counts have a separate purpose. Backend prompt evaluation counts can reflect caching.

Historical generation uses the original template. The optional compact template asks for short supported facts with source identifiers and bare UNKNOWN otherwise. Both treat excerpts as data. Empty selections skip generation. The report distinguishes no candidates, failed eligibility and budget exhaustion. With overlap eligibility enabled, sufficient means the lexical rule passed. Without calibration the ordinary nonempty outcome is uncalibrated. Explicit conflicting key-value assertions can produce an ambiguous outcome and skip generation. This limited rule cannot recognize arbitrary prose conflicts. Neither a citation nor a nonempty ranking verifies support. A failed call, rejected admission or timeout remains a separate execution outcome.

[Selective memory](memory.md) has separate admission, scope and byte limits.

## Verification and recovery

The [verified path](agents.md) uses the same initial policy, labels and fitting. The optional evidence step checks query-bound facts in the retained ranking and can append one eligible passage without a second query embedding. It preserves existing source labels and reports an added source separately. The verifier does not change legacy conflict-driven skips or treat a skipped answer as a verified fact.

## Native token admission

The byte policy remains the default selection budget. With `--backend native --exact-fit`, evidence selection is bounded by the graph input byte limit. The generation tokenizer then checks the entire formatted chat, including instructions, question, labels, memory and assistant marker. Special tokens are already included. The full requested output allowance must still fit. Overflow rejects the request without dropping the question or silently selecting a smaller evidence set. This policy checks the selected set as a whole. It does not optimize ranking in token units.

## Context selection policies

[Frozen selection](policy-learning.md) can choose one of seven existing strategies on a lexical-only index. Use shadow mode to retain explicit settings. Learned mode rejects conflicting selector options. The original context budgets apply after selection.
