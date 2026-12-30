# Frozen context selection

Use this experiment to choose a context selector for an explicitly named lexical index. Ordinary requests have no policy model. The runtime reads one local JSON file on request and never trains, explores, writes back feedback or loads embedding weights for prediction. See [evaluation and reproduction](policy-evaluation.md).

## Boundary

The execution graph ranks once. Inside SelectEvidence the optional policy measures the empty prompt, builds a mask, extracts the features below from the existing hits, scores eligible actions and applies fallback. Only the effective selector runs. The graph retains its depth, deadlines, cancellation checks, corpus, admission, verification and generation limits.

The stable order is Top1, Top3, Top5, Cost (relevance per cost), Mmr, Knapsack (additive) and Adaptive. Legacy is a historical comparator. Top actions cap the existing TopK selector. Top3 and Top5 require the corresponding count allowance. Knapsack requires at most 64 candidates, 8192 available bytes and a count limit of 16 or less. Zero room or zero hits masks every action and returns NoEligible with no learned action, leaving the ordinary legacy path to handle empty evidence. Invalid budgets fail explicitly. Eligibility permits attempting a selector. The selector still enforces actual serialized bytes, count and per-source limits and can return insufficient evidence.

Use `--policy-mode shadow --policy-artifact PATH` with search or ask to observe a decision while retaining the requested strategy. `--policy-mode learned` executes the frozen choice. Conflicting explicit context settings or memory are rejected in learned mode. Only lexical retrieval on indexes without embeddings is supported. Use `--json` to see the recommendation. A shadow record cannot establish counterfactual answer quality.

## Input schema

The order below is part of `lexical-ridge-v1`. Counts are nonnegative integers represented as finite f64. Words use the lexical retrieval tokenizer. Flags are 0 or 1. No query ID, file name, expected answer, evaluation label, future latency or selection result enters the feature vector.

| Field | Meaning and domain |
|---|---|
| query_bytes | UTF-8 length, 1–8192 bytes |
| terms | Token count |
| numeric | Entirely numeric token count |
| identifiers | Count with underscore, hyphen, dot or mixed letters and digits |
| unique_fraction | Distinct tokens divided by token count, 0–1 |
| compound | and, both, plus or also flag |
| compare | compare, versus, vs, between or difference flag |
| structured | JSON, CSV, list or table flag |
| hits | Ranked candidate count, at most 1000 |
| sources | Distinct document count |
| top_score | First lexical score in retrieval units |
| relative_gap | Top minus second divided by max of absolute top and 1e-12, zero for a single hit |
| score_mean | Arithmetic mean lexical score |
| score_sd | Population deviation in score units, nonnegative |
| allowance_bytes | Remaining bytes after empty rendering and evidence cap |
| top_cost_fraction | First raw passage bytes divided by allowance, may exceed one |
| total_cost_fraction | All raw passage bytes divided by allowance, may exceed one |
| min_bytes | Shortest candidate in bytes |
| duplicate_fraction | One minus distinct digest fraction, 0–1 |
| top_overlap | Fraction of distinct query terms in first passage, 0–1 |

Empty lists zero candidate statistics. Empty token sets yield zero ratios. Byte ratios use a denominator of at least one. Missing dense signals are unused. Nonfinite scores fail. Raw byte proxies exclude rendering overhead.

## Fitting and deployment

Compute population means and standard deviations with a running update over training rows only. Standardize by subtracting the mean and dividing by the deviation. Deviations at or below 1e-10 map to zero. Prepend one. For each eligible arm separately solve `(XᵀX + λI)θ = Xᵀr` in f64 with positive λ, including the intercept penalty. Cholesky and triangular solves avoid inversion. Ill-conditioned or nonfinite operations can fail explicitly. Normal equations can amplify conditioning problems.

Choose the largest finite dot product in action order, skipping untrained heads. The trace includes scores, best and second utilities, margin, initial and final actions, mask, timings and fallback. With fallback enabled, insufficient support (fewer than five observations), a value outside training extrema or a margin below the frozen threshold selects Adaptive when eligible, then the first eligible arm. Leverage `||L⁻¹x||₂` for the leading head uses its Cholesky factor. This diagnostic has no probability calibration.

The create-only artifact stores coefficients (intercept first), factors, counts, scaling, domain, seed, version, revision, reward, regularization, threshold and training and validation digests. Loading caps size at 1 MiB and checks ordered schemas, dimensions, numerical validity and selector identity, including source bytes. Even line-ending changes can require retraining. These compatibility checks do not authenticate the artifact. Use trusted local files. Floating-point results can differ across architectures.

## Partial feedback

Replay starts each arm at A = I and b = 0. LinUCB maximizes `xᵀ solve(A,b) + α ||L⁻¹x||₂` with seeded random tie-breaking. A callback reveals one reward after selection. Only that arm receives `A += xxᵀ` and `b += rx`. The evaluator separately computes regret against the best eligible reward. Greedy uses α = 0. Both use frozen training scaling. Supervised ridge has access to every eligible training outcome. Neither replay nor oracle scoring is available as an online runtime policy.
