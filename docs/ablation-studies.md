# Controlled comparisons

[Protocol](experimental-methodology.md) · [Evidence loss analysis](evidence-failure-analysis.md) · [PowerShell reproduction](reproducibility.md)

## Offline release measurements

The combined build on a Windows 11 Core i5-12450H with 16 GB RAM recorded 8,207 observations. This is a count of question-condition pairs, not independent questions. No generation calls were used. Five timing repetitions are nested under each question. Intervals below use 10,000 scenario resamples. Published values are rounded. Run the offline profile with the frozen lexical policy and MiniLM to reproduce the tables.

**Controls.** Routing agreed on intent and permitted policy for 77/77 held-out inputs. The 40 checked deterministic answers matched. Verification reproduced all 60 development and 150 held-out terminal findings, including 65 held-out mutation cases. These labelled controls test rules and differ from generated-answer quality.

### New retrieval workload

The collections set has 12 scenarios and 120 queries. The 108 requiring evidence contribute relevance metrics. All 120 contribute timings. Lower latency is preferable. The 95% intervals describe changes in MRR against lexical retrieval.

| Mode | Recall@1 | @3 | @5 | MRR@10 | nDCG@10 | Δ MRR interval | Mean warm ms |
|---|---:|---:|---:|---:|---:|---|---:|
| BM25 | .4815 | .7315 | .7917 | .7643 | .7857 | Reference | .0315 |
| Dense | .3843 | .8241 | .9059 | .7491 | .7515 | −.0577 to +.0253 | 19.465 |
| Hybrid | .5694 | .8410 | .9537 | .8653 | .8675 | +.0662 to +.1395 | 19.684 |

Hybrid improved reciprocal rank on 30/108, tied on 78 and lost on zero. Dense alone improved on 23, tied on 64 and lost on 21. The mean embedding components were 19.40 ms dense and 19.54 ms hybrid. The corresponding approximate sequential service rates were 31,780 lexical, 51 dense and 51 hybrid queries/s. First calls after opening the index took .046, 17.18 and 19.21 ms respectively, one sample per method.

Building a lexical-only index took 69.9 ms and 208,896 bytes. The vector index took 2.81 s and 647,168 bytes after model initialization. Both used the same 120 documents. The latter contained 132 chunks because token limits split long receipts. All scored retrieval methods used those same 132 chunks. VECTRA revision `2b3eebde83d3` loaded the local MiniLM revision `0b6dc4ef7c29`. The shared retrieval block peaked at approximately 162 MiB of sampled process memory. These outcomes do not change the historical retrieval study on different questions.

### Frozen policy and generalization

| Dataset | Utility N | Complete N | MMR utility | Adaptive | Proposed before fallback | Frozen | Frozen minus MMR 95% interval | MMR / frozen complete |
|---|---:|---:|---:|---:|---:|---:|---|---|
| Original test | 180 | 162 | .3348 | .2825 | .3135 | .3060 | −.0477 to −.0098 | 60 / 54 |
| Shift | 120 | 108 | .2442 | .1853 | .1962 | .1876 | −.0892 to −.0235 | 29 / 20 |
| New collections | 120 | 108 | .5732 | .5793 | .4928 | .5814 | +.0044 to +.0118 | 72 / 72 |

Additional controls make the ranking of strategies clearer. Each cell gives utility and the number of complete sets on the same denominators as above.

| Control | Original | Shift | Collections |
|---|---:|---:|---:|
| Legacy | .2752 / 49 | .2145 / 22 | .5654 / 70 |
| Top1 | .1518 / 21 | .1299 / 14 | .3531 / 36 |
| Top3 | .2093 / 34 | .1953 / 22 | .5167 / 60 |
| Top5 | .2888 / 49 | .1945 / 22 | .5573 / 70 |
| Cost | .2692 / 44 | .2239 / 25 | .5566 / 70 |
| Knapsack | .2886 / 49 | .1945 / 22 | .5572 / 70 |
| Rule | .2236 / 37 | .2028 / 22 | .5941 / 70 |
| Seeded random | .2457 / 42 | .1827 / 20 | .4924 / 59 |
| Utility oracle | .3864 / 61 | .2751 / 30 | .6302 / 72 |

The rule exceeded learned utility on collections while covering two fewer complete sets. It is a separate control from the seven fixed arms. The original MMR, Adaptive, learned and utility oracle means reproduced to four decimals. Original test fallback occurred 62 times outside training ranges and 20 times for low margin. Average utility changes within these groups versus the original proposals were −.0135 and −.0252. Shift had 108 domain fallbacks with a mean change of −.0096. On collections, 97 domain and nine margin fallbacks changed utility by +.1043 and +.0570 respectively. These are diagnostic within-question comparisons. The collections improvement relies heavily on the existing fallback. It does not establish learned generalization to new domains.

### Source quality and cost

Recall and precision average over evidence-required questions. The other means include unsupported questions. Regret is utility lost relative to the fixed action oracle on the same question. The journal retains the budget and family breakdowns in the corresponding summary.

| Split | Selector | Recall | Precision | Redundancy | Evidence B | Rendered B | Abstained | Regret |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| Original | MMR | .4774 | .1746 | .1720 | 304.5 | 703.4 | 14/180 | .0516 |
| Original | Frozen | .4331 | .2164 | .1653 | 257.4 | 647.6 | 13/180 | .0804 |
| Shift | MMR | .3765 | .2079 | .1523 | 403.5 | 826.8 | 6/120 | .0308 |
| Shift | Frozen | .2978 | .2378 | .1349 | 226.1 | 635.0 | 4/120 | .0875 |
| Collections | MMR | .7901 | .2810 | .1808 | 372.7 | 786.7 | 0/120 | .0570 |
| Collections | Frozen | .7747 | .3537 | .2224 | 238.5 | 642.9 | 0/120 | .0488 |

On collections the frozen selector matched complete coverage with fewer evidence bytes, yet it missed more individual required paths and abstained on none of the 12 unsupported requests. Coverage alone hides both effects.

### Budget and depth frontier

MMR is the reference. Quality here is full evidence coverage on the 162 original evidence-required questions. Utility and costs cover 180 questions. Differences are paired against MMR. Time covers selection on frozen rankings. Timing variation can change the observed frontier.

| Condition | Complete | Utility | Mean evidence B | Mean µs | Δ utility 95% interval |
|---|---:|---:|---:|---:|---|
| MMR | 60 | .3348 | 304.5 | 85.8 | Reference |
| −128 prompt bytes | 51 | .2921 | 271.1 | 82.3 | −.0622 to −.0232 |
| +128 prompt bytes | 67 | .3745 | 332.4 | 87.5 | +.0202 to +.0594 |
| At most three passages | 40 | .2436 | 190.0 | 73.5 | −.1350 to −.0498 |
| First ten candidates | 59 | .3303 | 304.3 | 44.1 | −.0147 to +.0009 |
| Frozen policy | 54 | .3060 | 257.4 | 90.7 | −.0477 to −.0098 |

The larger ceiling recovered three previously infeasible cases and four previously feasible selector misses. No missing path was recovered. A result above the original coverage oracle of 61 is possible because the feasible set changed. On shift this change raised coverage from 29 to 32 of 108. On collections it stayed at 72 of 108. There were zero generation tokens and no technical failures in the completed offline comparison. Shared context blocks peaked near 34 MiB each.

On the original test all five MMR variants traded cost against coverage and were efficient under the declared objectives. On collections, Adaptive matched MMR coverage at 240.2 versus 372.7 mean evidence bytes and 244.0 versus 245.0 µs. The small timing difference should not be interpreted as reliable acceleration. The per-run report and `summary.json` include all eligible points, group and budget breakdowns, and paired comparisons. The journal records individual arm choices. Raw proposals and utility oracle results are diagnostic.

## Matched native QA and verification

The completed CPU run used 18 held-out questions, three per family, and 48 scored generations plus one warm-up. Two earlier attempts stopped at memory admission before any scored answer. The first stopped at load and the second after one warm-up. They are excluded. The completed block peaked at 3,555 MiB sampled working set. All 15 gold evidence sets fit. Only 12 of 15 had every required source in the frozen top 20. The gold intervention bypassed candidate retrieval and selector abstention, retaining the same prompt renderer and output cap.

| Condition | Complete /15 | Strict facts /12 | Strict total /18 | Normalized /18 | Format /18 | Correct bare UNKNOWN /6 | False bare UNKNOWN /12 |
|---|---:|---:|---:|---:|---:|---:|---:|
| MMR | 9 | 1 | 5 | 7 | 12 | 4 | 6 |
| Learned | 9 | 1 | 6 | 7 | 10 | 5 | 4 |
| Gold diagnostic | 15 | 3 | 3 | 6 | 8 | 0 | 2 |

| Condition | Calls | Prompt bytes | Prompt tokens | Output tokens | Selection through scoring, s | Valid cited substantive | Verified support |
|---|---:|---:|---:|---:|---:|---:|---:|
| MMR | 15 | 12,497 | 2,744 | 87 | 49.83 | 3/3 | 0/18 |
| Learned | 15 | 10,954 | 2,287 | 79 | 42.98 | 2/2 | 0/18 |
| Gold | 18 | 8,096 | 1,919 | 132 | 43.01 | 6/6 | 0/18 |

MMR and learned reproduced the previous strict counts and generation token totals. Gold improved strict factual correctness by two questions, both single-source lookups. It lost four total-score abstentions versus MMR. The paired strict total difference was −11.1 percentage points with an interval from −38.9 to +16.7. The sample cannot establish a general effect.

**Failure attribution.** MMR and learned each had three retrieval losses and three feasible sets missed by every eligible action. Among their nine complete sets, three conflicts ended in correct abstention. Six factual cases failed the joint requirement of correctness and verified support, including one strictly correct answer for each arm. Four of those six produced UNKNOWN-prefixed replies despite complete evidence. Under gold, six of twelve factual replies still began with UNKNOWN. One two-source response supplied both values on separate cited lines and failed the required comma-separated answer contract. No response was truncated. No condition gave a substantive answer to any of the three unsupported questions. Each gold conflict and unsupported reply appended a citation to UNKNOWN. Empty gold evidence supplied no valid source for these unsupported citations. Scoring retained the original bare-UNKNOWN requirement.

**Shared-output verification.** Unverified scoring passed 14 of 54 condition records (three correlated versions of 18 questions). The existing verifier accepted zero and rejected 54. One bounded deterministic recovery opportunity per rejected response rescued zero and made no extra calls. Both checked conditions therefore had zero end-to-end strict successes and undefined accepted-answer risk. This result includes five strictly correct factual responses without verified support. It highlights limited verifier coverage on this grammar. It cannot show that every rejected claim was false or that regeneration would fail. No infrastructure failures occurred in the completed pilot.

## Selective execution and output limits

The native backend ran one pass on 19 prompts. Four lack strict validators. The baseline subset overlaps the tool and model groups, which are defined by the router. The tool group uses deterministic execution in selective mode. Routing accuracy is measured separately on the labelled routing controls above. Totals exclude warm-up.

| Group | Mode | Calls / prompts | Strict | Seconds | Prompt / generated tokens | Truncated |
|---|---|---:|---:|---:|---:|---:|
| Original baseline | Direct | 12/12 | 4/10 | 73.905 | 2226 / 372 | 2 |
| Original baseline | Selective | 10/12 | 5/10 | 65.896 | 2173 / 308 | 2 |
| Tool | Direct | 7/7 | 2/7 | 34.942 | 180 / 289 | 1 |
| Tool | Selective | 0/7 | 7/7 | .0004 | 0 / 0 | 0 |
| Model | Direct | 12/12 | 3/8 | 79.230 | 2222 / 426 | 3 |
| Model | Selective | 12/12 | 3/8 | 75.097 | 2250 / 383 | 2 |
| Mixed | Direct | 19/19 | 5/15 | 114.172 | 2402 / 715 | 4 |
| Mixed | Selective | 12/19 | 10/15 | 75.097 | 2250 / 383 | 2 |
| Mixed | Direct capped at 16 | 19/19 | 5/15 | 63.191 | 2402 / 237 | 12 |

Selective execution invoked the model on 63.2% of requests. It saved 34.2% of mixed wall time, with a paired mean difference of −2.06 s per prompt (95% interval −3.49 to −.80 s). All five additional strict passes came from the tool group. Model-dependent executions can use different prompts. None of the seven avoided calls came from that group. The cap reduced mean time by 2.68 s (interval −3.75 to −1.58 s) but increased truncation. No truncated answer passed a validator. There were zero infrastructure failures across the 57 observations. The block peaked at 3,550 MiB. The earlier Ollama chart used three passes and a different backend. The two percentages are workload-specific.


## Native prefix reuse

Nine prompts ran twice per mode in reversed block order. The totals below cover 18 requests per mode. The first-sample column is the mean native time to first sample. The paired unit for timing is a prompt averaged across passes.

| Reuse | Logical / new / reused tokens | Prompt s | Generation s | First sample ms | Total s | Output tokens | Strict |
|---|---:|---:|---:|---:|---:|---:|---:|
| Off | 2412 / 2412 / 0 | 33.431 | 2.840 | 1899 | 38.303 | 44 | 12/18 |
| On | 2412 / 1078 / 1334 | 15.873 | 2.958 | 907 | 20.386 | 44 | 12/18 |

All 18 output pairs matched exactly. The mean latency difference was −995 ms per prompt (95% interval −2246 to −76 ms). Identical and partial requests reused 310 and 300 tokens per pass. The unrelated short request shared just five tokens. Changes to system instructions and session scope each produced zero reuse, as did every disabled call. The partial case hit its generation limit each pass. Both mapping tasks also failed strict checks in both modes. No infrastructure failure occurred. The peak per-request working set was about 3,550 MiB in both modes. Adjacent requests share state by design, so prompt resampling cannot capture uncertainty across independent session histories.


## Separate backend comparison

The CPU comparison ran native first, released it and then ran Ollama 0.40.25. Each block had one warm-up followed by the same five requests. The decode exercise lacks a correctness label. Both used local Llama 3.2 3B Q4_K_M. The native GGUF digest starts with `dde5aa3fc5ff` and the Ollama manifest digest with `a80c4f17acd5`. The identifiers cover different objects.

| Runtime | Strict | Prompt / output tokens | Prompt s | Generation s | Wall s | Truncated |
|---|---:|---:|---:|---:|---:|---:|
| Native | 4/4 | 490 / 37 | 7.963 | 3.634 | 12.131 | 1/5 |
| Ollama | 1/4 | 565 / 45 | 4.231 | 4.131 | 8.910 | 3/5 |

Two of five raw outputs matched. Both decode runs reached the cap. Ollama also reached it on the medium and long prompt cases. The paired wall-time difference averaged −644 ms per request (descriptive interval −1334 to −232 ms). Order, templates, prompt accounting, runtime defaults and different output lengths confound the contrast. Neither backend failed at the infrastructure level. Sampled peaks were 3,548 MiB for AETHER and 2,336 MiB for candidate Ollama processes at different times. Candidate attribution is approximate. These figures cannot establish a backend speed or memory advantage.

## Audit scope

Independent checks over the private journals covered 8,207 offline and 139 live condition records. The latter represent 144 scored calls plus six warm-ups, with some deterministic answers, abstentions and repeated prefix measurements. All 150 calls including warm-ups generated 1,815 tokens. Auditing checked record identities, counts, trace digests, token totals, strict QA scores, historical source sets, summary means and frontier membership. The offline source fingerprint began `b5a718b9a302` and the live one `a350457e1505`. The later build includes revised handling for missing assets, failed runs and truncated selective outputs. Each run records its own executable and dependencies. These checks use the same collected observations and are independent of the summary implementation. They do not establish reproducibility on a second machine.
