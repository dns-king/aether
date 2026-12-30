# Evaluating evidence policies

The [learning design](policy-learning.md) limits predictions to existing selectors. The primary outcome is evidence utility. Answer correctness is measured separately.

## Local reproduction

From the repository root in PowerShell, choose a new directory for every study. Release commands emit JSON on stdout and the run directory on stderr. The global output directory holds UUID runs. The dataset directory and model file are created once. The default build is sufficient through overhead. Build with `--all-features` to reproduce the combined executable, or `--features native-llama` for native QA alone. See [native setup](native-inference.md).

```powershell
cargo build -p aether-cli --release --locked --offline
$a = ".\target\release\aether.exe"
$out = "benchmarks/results/study-$([guid]::NewGuid())"
$d = "$out/data"
$p = "$out/policy.json"
& $a policy list
& $a policy dataset --dataset $d --output $out --dry-run
& $a policy dataset --dataset $d --output $out
& $a policy baselines --dataset $d --output $out
& $a policy train --dataset $d --artifact $p --output $out
& $a policy inspect --artifact $p
foreach ($stage in 'evaluate','ablation','simulate','generalization','overhead') {
    & $a policy $stage --dataset $d --artifact $p --output $out
    if ($LASTEXITCODE) { throw "Failed $stage" }
}
$q = (Get-Content "$d/test.jsonl" -First 1 | ConvertFrom-Json).sample.query
& $a policy recommend --index-dir $d --index test --artifact $p $q
& $a search --index-dir $d --index test --policy-artifact $p --policy-mode shadow --json $q
& $a search --index-dir $d --index test --policy-artifact $p --policy-mode learned --json $q
```

For the optional QA comparison explicitly set `AETHER_NATIVE_MODEL_PATH` to a local compatible llama3.2:3b Q4_K_M GGUF. Check available physical memory before running. No download or model server is needed.

```powershell
cargo build -p aether-cli --release --all-features --locked --offline
& $a policy grounded-qa --dataset $d --artifact $p --output $out --dry-run
& $a policy grounded-qa --dataset $d --artifact $p --output $out --backend native --threads 4 --threads-batch 8 --max-tokens 48 --memory-policy reject --base-url http://127.0.0.1:1
```

## Design

Seed 42 plus split ordinal drives synthetic values. Training, validation, test and shift have 48, 12, 18 and 12 separate scenarios respectively, each with ten questions and ten one-chunk documents. Domain names, entity IDs and wording sets differ across snapshots. Shared structures include lookup, paraphrase, identifier, multiple facts, conflict, unsupported, redundant, ambiguous, limited and structured requests. Shift changes the identifier syntax, length extremes, repetitive text, instructions, budgets and comparison structure. A separate hand-authored technical fixture contains seven questions. It is small and has no independent human adjudication. Zeroing four lexical score statistics tests missing signals on frozen rankings. It does not simulate an actual search failure.

Each split uses an isolated lexical index. Labels refer to source files, each representing one passage. Retrieve up to 20 candidates once per question, fingerprint that list and score every eligible selector plus Legacy against the same list. Default evidence count is five. Capacity is 2048 with 48 output and 128 framing reserve. The byte ceiling is the smaller of 1872 and the question budget. Evidence allowance also accounts for empty rendering and the configured evidence limit. JSONL includes measured durations, selected sources, costs, sufficiency and pairwise whitespace-token Jaccard redundancy (zero for fewer than two passages). Stable dataset digests exclude durations. The manifest captures build and run metadata. Keep these files local.

For supported facts, reward is 0.55 times complete-set coverage plus 0.25 times required-source recall plus 0.10 times selected-source precision plus 0.10 times unused evidence allowance fraction. Missing every required source scores zero. Conflicts require both sides for any credit. Unsupported requests score one only for selector abstention. Errors terminate the study separately. Averages omit undefined coverage, recall or precision. Budget savings alone cannot establish answer quality.

Training chooses the fixed action by mean utility. The rule uses Top5 for compound, comparison or structured requests, otherwise Top1 above a 0.2 relative gap and Top3 elsewhere. Unavailable fixed choices fall back to Adaptive. Random uses seed 42. Oracle maximizes per question over seven eligible arms, excluding Legacy. Regret is oracle minus chosen utility. All co-winners receive credit.

Ridge tries λ in {0.01, 0.1, 1, 10} and margins {0, 0.01, 0.03}. Validation selects the first highest mean under the primary weights. Two alternative weight vectors are sensitivity probes only. Each ablation refits with the same validation grid for λ, using the frozen margin only in the last variant. All widths share full extraction. Reported model bytes for ablations exclude the artifact envelope.

Paired intervals resample 18 held-out scenario groups with replacement 1,000 times using seed 827 and percentile endpoints. They describe sampling variation within a templated study. Ratios use aggregate denominators. Gap closed divides utility change by positive oracle headroom. Small manual and QA groups support descriptive results only.

Replay tunes α on validation seeds 1–3 and evaluates seeds 101–110. Each stream resets the learner and uses random order, family groups, changing required-source counts, test followed by shift, or a 40-question prefix. Reorderings reuse the same tasks. Exploration counts choices with lower estimated utility than the greedy maximum. Curves record cumulative reward, regret and action counts every 20 steps. No live traffic contributes feedback.

QA uses three questions each from six families across 18 test scenarios. The order rotates and reverses across conditions. Replay verifies selected paths and prompt lengths. Memory, prefix caching, streaming, exact fit and retries are disabled. The native backend uses the model chat template, greedy decoding, seed 42, context 2048 and up to 48 samples per call. One warm-up precedes up to 54 scored calls. Selector abstention emits UNKNOWN without generation. Strict facts require the exact value (multiple values separated by comma and space), followed by valid space-separated citations covering the required sources. Unsupported and contradictory cases require bare UNKNOWN. Completed substantive responses exclude UNKNOWN prefixes. Citation syntax and verifier support are separate diagnostics. Runtime includes selection through verification on pre-ranked candidates and excludes model startup and retrieval.

## CPU study

These release measurements used the combined build on a Windows 11 Core i5-12450H with 16 GB RAM. The study used synthetic and technical fixture documents only. Source digest prefix 9395d9d6612b, dataset a9c0964435d0, policy 2484a8b8cf20. Rebuilding the dataset and refitting on this machine reproduced the stable manifest and policy bytes.

MMR led the training actions. The oracle improved utility by 0.0434. On 275/480 questions the best reward was tied. Co-wins include ties. Unsupported abstention measures selector decisions before generation. Selection times come from one pass in fixed order and have potential order effects.


### Training outcomes across 480 questions

| Selector | Mean | Median | Complete | Recall | Precision | Evidence-B | Prompt-B | Redundancy | Unsupported-abstain | Median-µs | Co-wins |
|---|---|---|---|---|---|---|---|---|---|---|---|
| Adaptive | 0.3126 | 0.0000 | 35.2% | 44.9% | 18.6% | 241.7 | 622.9 | 0.1908 | 0.0% | 70.8 | 282 |
| Cost | 0.2792 | 0.0000 | 28.2% | 40.7% | 14.9% | 276.4 | 668.6 | 0.2490 | 16.7% | 60.1 | 257 |
| Knapsack | 0.2944 | 0.0000 | 30.3% | 42.2% | 15.5% | 290.9 | 683.0 | 0.2483 | 16.7% | 157.1 | 253 |
| Legacy | 0.2848 | 0.0000 | 31.2% | 42.4% | 17.1% | 285.1 | 675.1 | 0.2508 | 0.0% | 52.8 | — |
| MMR | 0.3268 | 0.1333 | 35.0% | 45.6% | 17.0% | 295.4 | 687.0 | 0.1849 | 14.6% | 75.7 | 275 |
| Oracle | 0.3702 | 0.1837 | 36.8% | 47.4% | 38.7% | 129.0 | 490.0 | 0.0596 | 16.7% | 61.2 | — |
| Top1 | 0.1479 | 0.0000 | 12.5% | 24.4% | 38.0% | 65.0 | 414.3 | 0.0000 | 0.0% | 55.5 | 318 |
| Top3 | 0.2263 | 0.0000 | 22.7% | 34.1% | 19.7% | 189.4 | 561.9 | 0.2415 | 0.0% | 58.5 | 296 |
| Top5 | 0.3012 | 0.0000 | 31.2% | 42.8% | 16.2% | 291.0 | 682.6 | 0.2476 | 16.7% | 61.5 | 257 |

### Held-out outcomes across 180 questions

| Selector | Mean | Median | Complete | Recall | Precision | Evidence-B | Prompt-B | Redundancy | Unsupported-abstain | Median-µs | Co-wins |
|---|---|---|---|---|---|---|---|---|---|---|---|
| Adaptive | 0.2825 | 0.0000 | 30.2% | 42.0% | 21.0% | 240.8 | 627.5 | 0.2110 | 0.0% | 113.8 | 109 |
| Cost | 0.2692 | 0.0000 | 27.2% | 39.7% | 14.5% | 272.4 | 671.8 | 0.2701 | 16.7% | 96.8 | 93 |
| Knapsack | 0.2886 | 0.0000 | 30.2% | 41.2% | 15.2% | 295.5 | 694.7 | 0.2741 | 16.7% | 233.8 | 93 |
| Learned | 0.3060 | 0.0000 | 33.3% | 43.3% | 21.6% | 257.4 | 647.6 | 0.1653 | 0.0% | 117.0 | — |
| Legacy | 0.2752 | 0.0000 | 30.2% | 40.9% | 17.8% | 287.4 | 684.2 | 0.2764 | 0.0% | 87.3 | — |
| MMR | 0.3348 | 0.1414 | 37.0% | 47.7% | 17.5% | 304.4 | 703.4 | 0.1720 | 5.6% | 123.6 | 103 |
| Oracle | 0.3864 | 0.2062 | 37.7% | 49.0% | 39.8% | 138.3 | 508.3 | 0.0751 | 22.2% | 97.2 | — |
| Random | 0.2457 | 0.0000 | 25.9% | 37.4% | 19.6% | 236.2 | 624.4 | 0.2124 | 5.6% | 110.3 | — |
| Rule | 0.2236 | 0.0000 | 22.8% | 35.0% | 27.0% | 206.9 | 587.5 | 0.1732 | 0.0% | 90.6 | — |
| Top1 | 0.1518 | 0.0000 | 13.0% | 24.8% | 38.3% | 66.1 | 422.7 | 0.0000 | 0.0% | 88.2 | 115 |
| Top3 | 0.2093 | 0.0000 | 21.0% | 32.9% | 18.6% | 189.9 | 569.5 | 0.3055 | 0.0% | 91.0 | 96 |
| Top5 | 0.2888 | 0.0000 | 30.2% | 41.2% | 15.5% | 295.7 | 694.6 | 0.2773 | 16.7% | 100.3 | 94 |

Complete coverage and recall exclude unsupported questions. Precision also excludes empty selections. Evidence and rendered prompt bytes are means. Co-wins only apply to the seven arms.

### Validation sensitivity across 120 questions

| Weights | λ | Margin | Mean | Fallbacks |
|---|---|---|---|---|
| [0.55, 0.25, 0.1, 0.1] | 10.0000 | 0.0100 | 0.3479 | 41 |
| [0.4, 0.2, 0.1, 0.3] | 10.0000 | 0.0000 | 0.3441 | 28 |
| [0.7, 0.2, 0.05, 0.05] | 0.0100 | 0.0100 | 0.3533 | 38 |

The first row defined the frozen evaluation. Different reward scales prevent direct comparison across rows.

### Frozen minus comparator

| Comparator | Utility-change | Paired-95%-interval | Coverage-pp | Evidence-saved | Gap-closed |
|---|---|---|---|---|---|
| Adaptive | 0.0236 | -0.0030 to +0.0544 | 3.1 | -6.9% | 22.7% |
| BestFixed | -0.0287 | -0.0481 to -0.0102 | -3.7 | 15.5% | -55.7% |
| Legacy | 0.0308 | -0.0031 to +0.0663 | 3.1 | 10.4% | 27.7% |
| Rule | 0.0825 | +0.0298 to +0.1426 | 10.5 | -24.4% | 50.6% |

The learned selector used 15.45% fewer evidence bytes than MMR and lost 3.70 percentage points of complete coverage. Its mean oracle regret was 0.0804. Its utility gain over Adaptive came with higher evidence cost and an interval crossing zero. The selector chose Adaptive 106, Cost 1, MMR 58, Top1 15. There were 62 domain and 20 margin fallbacks. Eligible prediction RMSE was 0.3386. The median numeric decision on the test pass was 1.40 µs.


### Mean utility by held-out family

| Family | MMR | Adaptive | Learned | Oracle |
|---|---|---|---|---|
| ambiguous | 0.5110 | 0.4427 | 0.4427 | 0.5782 |
| conflict | 0.6454 | 0.5309 | 0.6607 | 0.6818 |
| identifier | 0.6733 | 0.6812 | 0.7078 | 0.7525 |
| limited | 0.4336 | 0.4405 | 0.4009 | 0.4742 |
| lookup | 0.3455 | 0.3470 | 0.3460 | 0.3472 |
| multiple | 0.1297 | 0.0699 | 0.0972 | 0.1603 |
| paraphrase | 0.1000 | 0.0000 | 0.1000 | 0.1000 |
| redundant | 0.2945 | 0.1525 | 0.1476 | 0.3479 |
| structured | 0.1594 | 0.1600 | 0.1574 | 0.1996 |
| unsupported | 0.0556 | 0.0000 | 0.0000 | 0.2222 |

### Ablations

| Inputs | λ | Utility | Complete | Prompt-B | Model-B | Median-µs | Actions |
|---|---|---|---|---|---|---|---|
| cost | 10.0000 | 0.3265 | 34.6% | 634.5 | 27539 | 1.0000 | Adaptive 32, Cost 8, Knapsack 17, MMR 75, Top1 38, Top5 10 |
| fallback | 10.0000 | 0.3060 | 33.3% | 647.6 | 31787 | 1.1000 | Adaptive 106, Cost 1, MMR 58, Top1 15 |
| full | 10.0000 | 0.3135 | 33.3% | 651.3 | 31787 | 1.1000 | Adaptive 48, Cost 3, Knapsack 3, MMR 96, Top1 26, Top5 4 |
| query | 10.0000 | 0.2918 | 31.5% | 646.0 | 8120 | 0.9000 | Adaptive 64, Knapsack 3, MMR 76, Top1 7, Top3 29, Top5 1 |
| ranking | 10.0000 | 0.3000 | 32.7% | 602.7 | 17202 | 0.9000 | Adaptive 35, Cost 5, Knapsack 12, MMR 71, Top1 53, Top5 4 |

Cost features gave the best descriptive ablation result. Adding digest duplication and overlap did not improve this score. Fallback reduced mean utility. No test-driven model replacement followed. Shared extraction timing cannot isolate the incremental cost of each feature.

### Generalization

| Group | N | MMR | Adaptive | Learned | MMR-complete | Learned-complete | Fallbacks | Suboptimal-without-fallback | Actions |
|---|---|---|---|---|---|---|---|---|---|
| manual | 7 | 0.7967 | 0.7967 | 0.7967 | 100.0% | 100.0% | 7 | 0 | Adaptive 7 |
| scores_missing | 180 | 0.3348 | 0.2825 | 0.2825 | 37.0% | 30.2% | 180 | 0 | Adaptive 180 |
| shift | 120 | 0.2442 | 0.1853 | 0.1876 | 26.9% | 18.5% | 108 | 6 | Adaptive 108, MMR 3, Top1 9 |
| test | 180 | 0.3348 | 0.2825 | 0.3060 | 37.0% | 33.3% | 82 | 39 | Adaptive 106, Cost 1, MMR 58, Top1 15 |

Outside-domain fallback dominated the shifted set. All technical and masked-score cases fell back. Those scores measure Adaptive. Among decisions without fallback, 39/98 were suboptimal in the ordinary test and 6/12 under shift. These are small, selected groups.

Validation means at α = 0, 0.1, 0.5 and 1 were 0.3155, 0.3371, 0.3177, 0.3114. The study froze α = 0.1.

### Random-order replay, averages over ten seeds

| Policy | Reward | Mean | Regret | Mean-regret | Exploration | Stream-ms |
|---|---|---|---|---|---|---|
| adaptive | 50.8458 | 0.2825 | 18.7054 | 0.1039 | — | 0.0325 |
| fixed | 60.2606 | 0.3348 | 9.2906 | 0.0516 | — | 0.0333 |
| greedy | 53.6038 | 0.2978 | 15.9474 | 0.0886 | 0.0% | 4.5141 |
| linucb | 51.8698 | 0.2882 | 17.6814 | 0.0982 | 20.6% | 4.6920 |
| random | 45.9094 | 0.2551 | 23.6419 | 0.1313 | — | 0.0417 |
| ridge | 55.0860 | 0.3060 | 14.4653 | 0.0804 | — | 0.3848 |

### Mean reward by stream

| Order | Random | MMR | Adaptive | Ridge | Greedy | LinUCB | LinUCB-regret |
|---|---|---|---|---|---|---|---|
| random | 0.2551 | 0.3348 | 0.2825 | 0.3060 | 0.2978 | 0.2882 | 17.6814 |
| grouped | 0.2507 | 0.3348 | 0.2825 | 0.3060 | 0.2809 | 0.2762 | 19.8269 |
| changing | 0.2568 | 0.3348 | 0.2825 | 0.3060 | 0.2960 | 0.2882 | 17.6815 |
| shift | 0.2304 | 0.2986 | 0.2436 | 0.2587 | 0.2659 | 0.2609 | 24.3024 |
| limited | 0.2619 | 0.3280 | 0.2809 | 0.3103 | 0.2824 | 0.2922 | 4.0064 |

### LinUCB learning curve, cumulative mean counts

| Step | Reward | Regret | Top1 | Top3 | Top5 | Cost | MMR | Knapsack | Adaptive |
|---|---|---|---|---|---|---|---|---|---|
| 20 | 5.7098 | 1.5991 | 1.1 | 1.8 | 2.8 | 1.8 | 4.6 | 3.4 | 4.5 |
| 40 | 11.6882 | 4.0064 | 2.5 | 4.3 | 6.1 | 3.0 | 10.4 | 6.3 | 7.4 |
| 60 | 17.7016 | 5.8643 | 3.5 | 7.2 | 9.2 | 4.3 | 17.4 | 9.0 | 9.4 |
| 80 | 23.7829 | 7.3332 | 4.6 | 9.0 | 12.3 | 6.6 | 23.1 | 11.5 | 12.9 |
| 100 | 29.0233 | 9.2349 | 6.1 | 12.5 | 15.7 | 7.6 | 27.3 | 14.3 | 16.5 |
| 120 | 34.5834 | 11.7835 | 7.7 | 15.0 | 17.9 | 9.9 | 32.6 | 17.1 | 19.8 |
| 140 | 40.1503 | 14.0352 | 9.0 | 18.1 | 20.6 | 11.6 | 38.3 | 19.1 | 23.3 |
| 160 | 45.1664 | 15.7561 | 10.5 | 20.6 | 24.2 | 13.4 | 41.8 | 22.2 | 27.3 |
| 180 | 51.8698 | 17.6814 | 11.5 | 23.7 | 27.1 | 14.8 | 48.0 | 24.8 | 30.1 |

### LinUCB across families in random order

| Family | Mean | Mean-regret |
|---|---|---|
| ambiguous | 0.4173 | 0.1609 |
| conflict | 0.5693 | 0.1125 |
| identifier | 0.6604 | 0.0921 |
| limited | 0.4233 | 0.0510 |
| lookup | 0.2866 | 0.0606 |
| multiple | 0.0757 | 0.0846 |
| paraphrase | 0.0400 | 0.0600 |
| redundant | 0.1877 | 0.1601 |
| structured | 0.1381 | 0.0615 |
| unsupported | 0.0833 | 0.1389 |

LinUCB trailed greedy on random order. The last 20 pre-shift, first 20 shifted and last 20 shifted steps averaged 0.3352, 0.2251 and 0.2101. Changing task difficulty confounds recovery. Stream times include evaluator work.

### In-process overhead

| Operation | N | Median-µs | P95-µs |
|---|---|---|---|
| eligible | 1000 | 0.6000 | 0.8000 |
| features | 1000 | 8.4000 | 11.9000 |
| load | 100 | 307.8500 | 468.8300 |
| normalize | 1000 | 0.6000 | 0.8000 |
| numeric | 1000 | 1.4000 | 1.7000 |
| optimize | 1000 | 94.8000 | 139.2200 |
| predict | 1000 | 0.1000 | 0.2000 |
| routed_search | 1000 | 315.0500 | 375.3200 |
| select | 1000 | 0.3000 | 0.4000 |
| total_decision | 1000 | 10.8000 | 14.7000 |
| uncertainty | 1000 | 0.3000 | 0.5000 |

Numeric totals sum timed substeps. Clock granularity matters at this scale. Load reopens and validates a file with uncontrolled OS cache. Twenty separate CLI inspect processes, including JSON output redirected to null, took a median 39.46 ms. Routed search uses an open index without generation. The policy file was 32,715 bytes, coefficients 1,176 and stored factors 24,696 bytes. Peak sampled process working set for overhead was 27.6 MiB. This includes the evaluator and dataset. Temporary vectors, token sets and allocator overhead were not separately profiled. No end-to-end speedup follows from these microbenchmarks.


### Native QA, 18 matched questions

| Policy | Strict-facts/12 | Strict/18 | Complete/15 | Correct-UNKNOWN/6 | False-UNKNOWN/12 | Substantive | Valid-cited | Verified |
|---|---|---|---|---|---|---|---|---|
| adaptive | 1 | 6 | 9 | 5 | 4 | 3 | 3 | 0 |
| fixed | 1 | 5 | 9 | 4 | 6 | 3 | 3 | 0 |
| learned | 1 | 6 | 9 | 5 | 4 | 2 | 2 | 0 |

### Native QA costs, sums except peak

| Policy | Calls | Prompt-B | Prompt-tokens | Generated | Seconds | Peak-MiB |
|---|---|---|---|---|---|---|
| adaptive | 15 | 10905 | 2398 | 91 | 43.1 | 3560.0 |
| fixed | 15 | 12497 | 2744 | 87 | 47.5 | 3560.1 |
| learned | 15 | 10954 | 2287 | 79 | 40.6 | 3558.7 |

Fixed means MMR. The GGUF digest begins dde5aa3fc5ff. Threads were 4 for generation and 8 for prompt processing, batch 256 and micro-batch 128. A first run stopped at memory admission after warm-up and contributed no scored answers. The completed run used 45 scored generations plus one warm-up. Prompt bytes include rendered contexts for skips. Backend tokens count actual calls. Each policy skipped three calls. The prompt evaluation and generation counts exclude warm-up.

Strict total correctness tied Adaptive and exceeded MMR by one question (5.56 percentage points). All three scored 1/12 on factual answers. Several responses attached a citation to UNKNOWN, failing the bare abstention rule. Syntactically valid source labels do not establish verified claim support. None passed the cited-support check. Despite lower token counts for learned selection, this pilot cannot establish improved correctness or equivalent quality. The historical default remains unchanged.

### Where evidence was lost

An independent pass joined the test rankings to stored chunk paths in index order. Of 162 questions requiring evidence, 124 contained all required sources somewhere in the top 20. At least one eligible action returned the full set on only 61. MMR obtained 60, learned obtained 54. The difference came from redundant-reference questions (6 versus 3), ambiguous pairs (8 versus 6) and limited requests (9 versus 8). Neither strategy completed any of the 18 structured requests. No selector could recover sources absent from its ranking. A utility oracle optimizes the composite reward, so its coverage need not generally equal the maximum attainable coverage.

Five training features were constant (numeric count, comparison flag, candidate count, source count and exact duplicate fraction). Their standardized values were zero. They could still trigger domain fallback. The shift changed several properties together. Mean query length rose from 56.6 to 92.9 bytes, mean top-passage cost relative to room rose from 0.134 to 0.459, and mean pairwise candidate Jaccard overlap using lowercase whitespace tokens rose from 0.228 to 0.239. Nearly identical references are distinct by digest. The study cannot isolate individual causes of failure.

The QA table counts bare UNKNOWN as an abstention. Counting malformed UNKNOWN-prefixed outputs as refusals too, the factual refusal counts were 9/12 for MMR, 9/12 for Adaptive and 10/12 for learned. Strict scoring did not credit them. The technical set and synthetic templates cannot establish performance on independent user traffic.
