# Dashboard

`aether serve --no-browser --port 0` selects a free port. Open the printed URL in a modern browser on the same machine. Use Tab and Enter to move through the controls. On narrow screens the navigation scrolls horizontally. Dark mode is session-local.

- **Overview** shows a rolling 48-sample physical memory history. Available RAM is machine-wide. Candidate attribution can include external processes serving other clients. The monitor checks installed Ollama tags periodically. Native file presence does not certify compatibility.
- **Playground** offers automatic, deterministic, direct, verified, planning and routing modes. Automatic requests can require a backend. The token cap cannot exceed the configured limit. Use Cancel for cooperative interruption.
- **Graph** displays the last planned or executed graph. Input IDs identify dependencies. Scroll horizontally and select a node for its operation, state, recorded duration and diagnostic JSON. Planned nodes have no actual duration.
- **Retrieval** opens named indexes from `--index-dir`. Use [CLI indexing](retrieval.md) to add documents. Search leads with the ranking. Inspect leads with evidence. Ask requests generation when the context permits. Verify enables the existing structured checks. Expand once opts into bounded recovery without a second generation. Inspect JSON for coverage-independent selection reasons, redundancy costs and fallback. The demo builds a private temporary index from three embedded public text snippets. No personal folders are scanned.
- **Verification** checks supplied structured references. The findings distinguish format, citation validity and support. A supported field does not validate the rest of a document.
- **Benchmarks** looks directly inside `--output` for suite directories. Point the server at the parent of saved runs. Inspection audits each local run. Use Compare for compatible pairs. Export saves a local JSON summary. The audit receipt for the example starts with `e3a9036d8525`. It is an aggregate projection of a 172-condition smoke capture on a working tree based at `9173aa2`. The snapshot excludes the original journals. Use the [suite](reproducibility.md) to collect fresh data. A frontier label means empirical efficiency on that matched workload.

![Benchmark explorer showing an audited public smoke snapshot](images/benchmarks.png)

## Release measurements

On a Windows 11 i5-12450H, twelve alternating launches per build gave median version-command times of 13.87 ms CLI-only and 14.86 ms default. The deterministic calculator CLI took 14.85 and 14.97 ms respectively. Five server launches took a median 31.49 ms to the printed listener address. This excludes browser startup and model discovery.

With a deliberately unreachable model endpoint, no browser and one local client, the server used 17.18 MiB working set after one second and 0.109 process CPU seconds over ten idle seconds. In 200 sequential samples, median health latency was 2.28 ms. Submitting the calculator request and polling to completion took 60.89 ms median including resource sampling and fresh HTTP connections. The median executor trace was 0.042 ms including 0.0165 ms routing. The direct command and HTTP timings measure different boundaries.

Working sets at requests 1, 24, 100 and 200 were 17.76, 18.34, 18.52 and 18.52 MiB. The process had eight threads and one socket at each checkpoint. Retention stopped at 24 jobs. These short-run samples cannot establish long-term stability. Browser and external process memory are excluded.
