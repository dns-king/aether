# Matched benchmark protocol

Run `aether suite` with a release build. It extends the existing benchmark crate and reuses the route, verification, inference, ranking, rendering, policy and telemetry APIs. [Reproduction](reproducibility.md) describes inputs, commands and audits. [Ablations](ablation-studies.md) and [evidence losses](evidence-failure-analysis.md) separate measured outcomes from diagnostic upper bounds.

| Study | Primary measurement | Match and order |
|---|---|---|
| Routing | Intent plus allowed policy agreement | Existing 77 held-out requests, deterministic answers checked where labelled |
| Verification | Expected terminal finding | 60 development and 150 held-out synthetic cases, never mixed with live claims |
| Retrieval | Reciprocal rank of first relevant path within ten | One shared index for all enabled modes, rotating mode order by query and round |
| Context | Complete-set coverage, then fixed policy utility | Identical lexical rankings, rotations by query and repetition |
| QA | Historical strict correctness | 18 held-out questions, rotated and reversed MMR, frozen and gold order |
| Selective | Strict task validator where defined | Same 19 inputs with rotating direct, selective and direct capped at 16 |
| Prefix | Newly evaluated prompt tokens, latency and output parity | Same nine inputs twice per mode, reversed block order |
| Backend | Existing strict checks and cost | Five matched prompts in separate native then Ollama blocks |

## Evidence controls

The original training inputs determine the best fixed arm. The suite loads the existing artifact, checks compatibility and the training and validation digests, and never fits coefficients. Test and shift are regenerated from original definitions. Pre-selection features, labels and ranked candidate fingerprints must match archived rows. Runtime ranking and policy functions receive no answer labels. Only the benchmark harness computes outcome and oracle scores.

The separate versioned collections fixture combines 12 hand-authored item, setting, identifier, location and role tuples with deterministic stock, ticket, transfer, custody, conflicting notices, old inventory and repetitive receipt documents. Each scenario has ten questions, including an insurer absent from the documents, three-field JSON and a deliberately tight release request. Paths rotate across scenarios. Source labels identify files, not answer strings. Exact question and document collisions against all original splits fail construction. Shared syntax and small group count limit independence. The fixture is evaluation-only.

Lexical context indexes use one chunk per file. Retrieval quality uses the same semantic index for all three modes when MiniLM is available. Its token limit can split long documents. We collapse duplicate paths in rank order before scoring. Recall at k is the fraction of relevant files in the first k unique paths. nDCG uses binary relevance with logarithmic discounts. Unsupported questions contribute latency but have undefined retrieval relevance scores. Build measurements distinguish lexical-only and vector indexes. First query times use an already opened index and uncontrolled filesystem caches. Throughput is the reciprocal of mean measured service time, excluding startup and journaling.

The [existing utility](policy-evaluation.md) is fixed. Only MMR varies depth, count or prompt ceiling, one at a time. The depth-ten arm takes a prefix of the same twenty candidates. This tests selection on fewer candidates and does not measure reduced indexing or search time. The smaller byte ceiling cannot drop below empty prompt plus one. The larger ceiling is still capped by framing and output reserves. Relative cost in utility changes when the denominator changes, so compare absolute bytes and coverage separately. Proposed actions before fallback are diagnostic only.

## Measurement and uncertainty

A lightweight question has five timed repetitions in the offline profile. Rank timings exclude the first pass. A question contributes its median as one timing observation. Live QA and selective comparisons use one scored pass. Prefix timing averages two paired passes per prompt. Warm-ups are unscored. Calls are serial and live blocks enforce memory rejection. Peak working sets are sampled per experiment and can miss brief spikes. Shared execution means peaks cannot be attributed independently to every selector. Clock frequency, thermal conditions and competing processes are uncontrolled.

The summary reports metric-specific sample sizes, arithmetic means, sample deviation, median, IQR and percentiles. P90 and P95 are omitted below 20 samples. Empty denominators are undefined. Paired differences are candidate minus reference, with relative change undefined at zero baseline. Higher, equal and lower refer to numeric differences, so lower latency is preferable. Percentile intervals use 10,000 paired resamples with seed 827, drawing whole scenario groups with replacement. Repeated timings stay nested. Unlabelled values and absent pairs are excluded from the relevant statistic. Missing planned records fail the audit. Cluster intervals on a handful of synthetic scenarios describe this workload only.

A selector is empirically dominated only if another achieves at least its mean complete coverage, at most its mean raw evidence bytes and at most its mean selection latency, improving at least one. The frozen arm includes feature and decision cost. Ranking is excluded. The frontier omits aliases, oracles, pre-fallback proposals and rule/random controls. The same definition applies separately to each corpus. It does not imply statistically reliable dominance, a universal optimum or a production change.

## Live interpretation

The local CPU comparisons use greedy sampling, seed 42, context 2048, four generation threads, eight prompt threads (four requested for the separate backend comparison), batches 256/128 and no persistent memory. Explicit prefix reuse is limited to its own study. Ollama and native may have different templates, tokenization, runtime scheduling and residency. The backend contrast is descriptive.

Gold draws the labelled files from the corpus, including files missing from retrieval, with the identical production renderer and ceiling. Unsupported gold uses empty evidence. Infeasible gold remains a recorded row with undefined answer quality. The factual contract requires the exact value or comma-separated pair and valid space-separated citations covering all required paths. Other targets require bare UNKNOWN. The normalized diagnostic removes known citations, ignores whitespace and case, and trims terminal periods. It cannot replace strict scoring. A completed syntactically cited answer can fail grounded verification.

Verification compares the same generated answer before checks, after verification and after one bounded deterministic value recovery on the supplied evidence. Rejections count against end-to-end correctness. Risk conditions on accepted answers. This design isolates verification with zero extra inference calls. It does not estimate the value of a second generation or expanded retrieval. Selector abstentions also remain in totals. Trace hashes permit audit of private raw records.
