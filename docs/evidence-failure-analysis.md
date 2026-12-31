# Where evidence disappears

A complete set contains every required source path, including both conflicting notices. Unsupported queries have a separate abstention objective. They never enter the coverage denominator. The original frozen model (digest prefix `2484a8b8cf20`) and frozen reward are unchanged. See the [suite protocol](experimental-methodology.md) and [commands](reproducibility.md).

## Reproducing the historical population

We regenerated the synthetic documents, built new indexes and ranked the same queries. The suite checked question, label, ranking and feature identity against the original matrices. A separate offline check joined original hit indices to SQLite chunks in ID order, reconstructed the escaped prompts from source text, and checked selected paths and stage assignments. Both checks reproduced the historical counts.

| Remaining population | Original test | Original shift | Independent collections |
|---|---:|---:|---:|
| All questions | 180 | 120 | 120 |
| Require evidence | 162 | 108 | 108 |
| Required paths in corpus | 162 | 108 | 108 |
| Every path in top 20 | 124 | 82 | 108 |
| Complete subset fits | 113 | 47 | 95 |
| Any eligible action complete | 61 | 30 | 72 |
| MMR complete | 60 | 29 | 72 |
| Frozen policy complete | 54 | 20 | 72 |

The final two rows are alternatives. The preceding rows are nested. The seven eligible actions exclude Legacy. The complete-set oracle asks whether any arm covers every path. The utility oracle maximizes the weighted reward, including cost and precision. Neither selects evidence in ordinary execution.

## Mutually exclusive losses

| First loss for frozen policy | Test | Shift | Collections |
|---|---:|---:|---:|
| Corpus or annotation | 0 | 0 | 0 |
| Retrieval | 38 | 26 | 0 |
| Hard constraints | 11 | 35 | 13 |
| Feasible but missed by all seven arms | 52 | 17 | 23 |
| Wrong arm despite a complete alternative | 7 | 10 | 0 |
| Evidence complete | 54 | 20 | 72 |

The original test partitions into 162 cases. The 38 retrieval misses comprise 11 structured, 11 paraphrase, eight redundant-reference, four multi-fact and four ambiguous questions. The missing path may be absent from lexical results altogether or ranked beyond 20. This check cannot separate those two causes.

Of the 63 retrieved sets missed by every selector, 11 exceed the rendered prompt ceiling even with irrelevant passages removed. These comprise eight limited, two structured and one multi-fact request. The other 52 have a feasible witness. They include 12 multi-fact, 11 lookup, six ambiguous, five structured, five paraphrase, five conflict, four identifier, three redundant-reference and one limited request. This establishes a selection loss without identifying a unique heuristic responsible. Only seven further failures are attributable to the action choice. MMR missed one attainable case.

**Structured questions.** Of 18 requests requiring three paths, 11 lack at least one candidate, two have all candidates but exceed the byte limit and five have a legal subset missed by every action. Changing the policy among the same seven outputs cannot recover any of these 18.

## Exact feasibility

For a path-based label, a witness can be reduced to one chunk per required path. Removing unneeded passages preserves the target, relaxes count and source constraints and cannot enlarge serialized labels or raw text. The bounded search enumerates subsets of the required cardinality among matching candidates only, at most 15,504 subsets for 20 choose five. It tests distinct paths, the production selection limits, duplicate digests, same-source span overlap and verified references. It checks raw bytes separately and renders the entire HistoricalV1 prompt with real JSON escaping and citations. The ceiling is the smaller of the request budget and 2048 minus 48 output and 128 framing reserve. No memory records or blocked sources participate. Extra similarity penalties, whitespace normalization used by particular selectors and marginal-gain stopping are heuristic choices. The diagnostic does not optimize these.

The coverage stages stop at evidence unless a live record exists. Live records distinguish source availability, the selected set, answer correctness and cited support. A selector can abstain on contradictory evidence even after retrieving both sides. Complete evidence is insufficient to establish factual correctness.
