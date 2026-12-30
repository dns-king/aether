# Structured verification

The offline verifier accepts one JSON object. See [the example](../fixtures/verification/example.json). No corpus, weights or inference server are needed. The file is capped at 128 KiB. Each candidate allows 8,192 bytes each for question and answer, one scalar claim of at most 512 bytes, 32 references, 32 evidence records, 65,536 total evidence text bytes and 128 applicable assertion spans. Offsets are half-open UTF-8 byte ranges.

## Grammar and assumptions

Supply `question`, `answer` and `evidence`. Each source supplies a unique `label` and `text`. Optional `version`, `expected_version`, `stale` and `scope` constrain applicability. Offline source metadata is a caller assertion. Use trusted current references. The grounded runtime instead checks chunk identity against the opened index. Scoped memory requires an exact nonempty matching scope for M labels in offline inputs. Live grounded verification accepts document support only. A memory preference cannot certify a document claim.

- Ask “Which port does Station A use?” against “Station A uses port 620.” or “What is the port of Station A?” against “Station A port = 620”.
- Ask “What is the service interval of Aven relay T10?” against “Aven relay T10 requires maintenance after 137 hours.”
- Use `Lookup key` for explicit assignments. The grammar also recognizes simple codes, colors, keys, site field logs and attribute-for-subject statements. It checks exact alphanumeric identifiers, including digits, without substring matching. Separate statements by newline, semicolon or period followed by whitespace.
- The optional contract is `auto`, `integer`, `decimal`, `boolean`, `identifier`, `span` or `json`. Specify identifier for digit-only codes. A span must equal the bound field. JSON supports a single scalar field with the requested key. General prose, multiple values, nested JSON, time reasoning, arbitrary negation and cross-document entailment are outside this grammar.
- Plain base-ten decimals allow up to twelve fractional digits. Checked i128 cross-products avoid rounding for exact comparison. Decimal tolerance defaults to zero. For finite nonnegative tolerances with `rel_tol` below one, the optional floating comparison uses |a − b| ≤ max(abs_tol, rel_tol × max(|a|, |b|)) in candidate units. Integers and identifiers never use tolerance. Conversions cover milliseconds, seconds, minutes, hours, g and kg. Missing units, incompatible dimensions, unsupported conversion and overflow have separate binding reasons.

## Interpreting results

The original answer is retained. Completion, format, syntax, current references, citation presence, relevance, per-source matches and contradictory bindings are distinct observations. Labels such as [S1] and [M1] have request-local meanings. Repeated valid labels are allowed. Every cited label must support the claim. Ranges, unknown references and broken brackets are invalid. Spans identify applicable statements. A value elsewhere in the passage is insufficient. Explicit `not VALUE` can contradict the same value. Incompatible applicable positive assignments produce conflict. Unrelated assignments are ignored.

Infrastructure failure or truncation takes precedence, followed by invalid references, conflict, recognized format violations, missing claim-specific support for an otherwise matched answer, then factual status. Only supported claims are accepted directly. Invalid claims are rejected, unresolved cases abstain, and incomplete generation returns partial status. Bare UNKNOWN is an abstention, never a factual claim. The benchmark maps a withheld answer to UNKNOWN for final answer scoring. This can improve totals while decreasing answer coverage.

Optional `project: true` recognizes a narrow “The requested ATTRIBUTE is IDENTIFIER. [S1]” form. It requires one eligible identifier containing a letter and a digit, a matching key and one supporting source. The original format remains invalid. The separate projection qualifies only the extracted value. Neither the projection nor a successful scalar comparison verifies arbitrary surrounding prose.
