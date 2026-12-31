const $ = (id) => document.getElementById(id),
  el = (tag, text, cls) => {
    const n = document.createElement(tag);
    if (text != null) n.textContent = text;
    if (cls) n.className = cls;
    return n;
  },
  put = (id, ...kids) => $(id).replaceChildren(...kids),
  fmt = (v) => JSON.stringify(v, null, 2),
  ms = (v) => (v == null ? "—" : (v / 1e6).toFixed(2) + " ms"),
  mib = (v) => (v == null ? "—" : (v / 1048576).toFixed(1) + " MiB"),
  gb = (v) => (v / 1073741824).toFixed(2),
  svg = (t, attrs) => {
    const s = document.createElementNS("http://www.w3.org/2000/svg", t);
    for (const [k, v] of Object.entries(attrs)) s.setAttribute(k, v);
    return s;
  };
function box(title, ...items) {
  let a = el("article");
  a.append(el("h2", title), ...items);
  return a;
}
function row(k, v) {
  let r = el("div", null, "data");
  r.append(el("span", k), el("b", v ?? "Unavailable"));
  return r;
}
function details(k, v) {
  const d = el("details");
  d.append(el("summary", k), el("pre", fmt(v)));
  return d;
}
function button(label, fn) {
  let b = el("button", label);
  b.onclick = fn;
  return b;
}
const pages = [
  "Overview",
  "Playground",
  "Graph",
  "Retrieval",
  "Verification",
  "Benchmarks",
];
let token, job, busy, config, cap, ready, summary;
const paths = [
  "M3 3h7v7H3z M14 3h7v7h-7z M3 14h7v7H3z M14 14h7v7h-7z",
  "M4 5l7 7-7 7 M12 19h9",
  "M9 3h6v5H9z M3 16h6v5H3z M15 16h6v5h-6z M12 8v4H6v4 M12 12h6v4",
  "M17 10a7 7 0 1 1-14 0a7 7 0 1 1 14 0 M15 15l6 6",
  "M12 2l8 4v6q0 6-8 10-8-4-8-10V6z M8 11l3 3 5-5",
  "M3 3v18h19 M8 17V9 M13 17V4 M18 17v-6",
];
pages.forEach((k, i) => {
  const b = button(k, () => show(k)),
    s = svg("svg", { viewBox: "0 0 24 24" });
  s.append(svg("path", { d: paths[i] }));
  b.prepend(s);
  document.querySelector("nav").append(b);
});
function show(name) {
  if (!busy) put("notice");
  pages.forEach((k, i) => {
    $(k.toLowerCase()).hidden = k !== name;
    document
      .querySelector("nav")
      .children[i].classList.toggle("active", k === name);
  });
  put("current", name);
  document.querySelector("h1").textContent = name;
  window.scrollTo(0, 0);
}
show("Overview");
$("start").onclick = () => show("Playground");
$("theme").onclick = () =>
  put(
    "theme",
    document.body.classList.toggle("dark") ? "Light mode" : "Dark mode",
  );
async function api(path, body) {
  const r = await fetch("/api/v1/" + path, {
    method: body ? "POST" : "GET",
    headers: token
      ? { Authorization: "Bearer " + token, "Content-Type": "application/json" }
      : { "X-Aether": "local" },
    body: body && JSON.stringify(body),
  });
  const v = await r.json();
  if (!r.ok) throw Error(v.error);
  return v;
}
function error(e) {
  put("notice", e.message || "Connection lost");
}
const samples = [];
function availability() {
  if (!cap) return;
  const demo = $("index").value === "example",
    dense = cap.semantic && cap.weights && !demo;
  for (let o of $("ranking").options)
    o.disabled = o.value !== "lexical" && !dense;
  if (!dense) $("ranking").value = "lexical";
  let learned = $("selector").lastElementChild;
  learned.disabled = !cap.learned || $("ranking").value !== "lexical";
  if (learned.disabled && learned.selected) $("selector").value = "legacy";
  put(
    "availability",
    (demo ? "Bundled public fixture. " : "") +
      (dense
        ? "Vector modes require compatible index weights. "
        : "Lexical ranking available. ") +
      (ready
        ? "Evidence selection does not verify an answer."
        : "Model unavailable. Search and inspection work offline."),
  );
  $("ask").disabled = !ready || busy;
  $("mode").options[2].disabled = !ready;
  $("run").disabled = busy || (!ready && $("mode").value === "infer");
}
$("mode").onchange = $("index").onchange = $("ranking").onchange = availability;
$("checked").onchange = () => {
  $("recover").disabled = !$("checked").checked;
  $("recover").checked = false;
};
async function refresh() {
  const [sys, c, m] = await Promise.all(
    ["system", "capabilities", "models"].map((k) => api(k)),
  );
  cap = c;
  const a = sys.memory,
    r = sys.recent;
  ready =
    !c.blocked &&
    (config.backend === "native" ? c.native && m.native_file : m.installed);
  availability();
  put("state", r.some((v) => !v.state) ? "Executing" : "Runtime idle");
  if (!a.total) return;
  const used = (a.total - a.available) / 1073741824;
  samples.push(used);
  if (samples.length > 48) samples.shift();
  const tile = (label, val, foot) => {
    let t = el("article");
    t.append(el("small", label), el("div", val, "stat"), el("small", foot));
    return t;
  };
  put(
    "meters",
    tile("Inference backend", config.backend, config.model),
    tile(
      "Available RAM",
      gb(a.available) + " GiB",
      a.available / 1048576 < config.minimum_mib
        ? "Memory pressure"
        : "of " + gb(a.total) + " GiB",
    ),
    tile("AETHER process", mib(a.process), "Sampled working set"),
    tile("Ollama processes", mib(a.ollama_candidates), "Candidate attribution"),
  );
  let g = svg("svg", {
    viewBox: "0 0 480 150",
    role: "img",
    "aria-label": "System RAM in use, " + used.toFixed(2) + " GiB",
  });
  const hi = a.total / 1073741824;
  for (let i = 0; i <= 4; i++) {
    let y = 10 + i * 32;
    g.append(
      svg("line", { x1: 36, x2: 478, y1: y, y2: y, stroke: "var(--line)" }),
    );
    let text = svg("text", { x: 0, y: y + 4 });
    text.textContent = ((hi * (4 - i)) / 4).toFixed(1);
    g.append(text);
  }
  const pts = samples.map((v, i) => [
    478 - (samples.length - i - 1) * 9.3,
    138 - (v * 128) / hi,
  ]);
  g.append(
    svg("path", { d: "M" + pts.join(" L") }),
    svg("circle", { cx: 478, cy: pts.at(-1)[1], r: 4, fill: "var(--tone)" }),
  );
  put("memory", g);
  put("samples", used.toFixed(2) + " GiB · " + samples.length + " samples");
  put(
    "features",
    row(
      "Ollama",
      m.ollama
        ? m.installed
          ? "Model installed"
          : "Model missing"
        : "Unavailable",
    ),
    row(
      "Native CPU",
      !c.native
        ? "Not compiled"
        : m.native_file
          ? "File present"
          : "Weights missing",
    ),
    row(
      "Semantic search",
      !c.semantic
        ? "Not compiled"
        : c.weights
          ? "Directory set"
          : "Weights missing",
    ),
    row("Local indexes", $("index").length - 1),
    row("Processor", a.cpu),
    row("Memory policy", config.memory_policy),
  );
  put(
    "recent",
    ...(r.length
      ? r.map((v) =>
          row(
            v.id.slice(0, 8) + " · " + v.events + " events",
            v.state || "In progress",
          ),
        )
      : [el("p", "No requests yet. Start with a local calculation.")]),
  );
  if (c.blocked)
    put(
      "notice",
      "External generation may still be running. Confirm Ollama has stopped before restarting AETHER.",
    );
}
async function init() {
  token = (await api("session", {})).token;
  config = await api("config");
  put("version", "v" + (await api("health")).version);
  $("cap").value = $("cap").max = config.max_tokens;
  for (const name of await api("indexes"))
    $("index").add(new Option(name, name));
  for (const id of await api("benchmarks")) {
    $("base").add(
      new Option(id === "example" ? "Public example · smoke" : id, id),
    );
    if (id !== "example") $("other").add(new Option(id, id));
  }
  if (!$("other").length) {
    $("other").add(new Option("No local runs available", ""));
    $("other").disabled = true;
  }
  $("compare").disabled = true;
  $("other").onchange = $("base").onchange = () => {
    $("compare").disabled =
      $("base").value === "example" ||
      !$("other").value ||
      $("base").value === $("other").value;
    $("export").disabled = true;
    put("report");
  };
  await refresh();
  setInterval(() => {
    if (!document.hidden) refresh().catch(error);
  }, 5000);
}
for (let p of [
  "Calculate (25 + 5) / 3",
  "Compute the median of [4, 8, 12]",
  "Calculate the mean of [1, 2, 3] and explain it",
  "Explain cosine similarity.",
])
  $("examples").add(new Option(p, p));
$("examples").onchange = () => ($("prompt").value = $("examples").value);
$("examples").onchange();
$("claim").value = fmt({
  question: "Which port does Aria T0 use?",
  answer: "310 [S1]",
  evidence: [
    { label: "[S1]", text: "Aria T0 uses port 310. Aria T0A uses port 827." },
  ],
});
$("cancel").onclick = () => {
  if (job) api("requests/" + job + "/cancel", {}).catch(error);
};
async function submit(path, body, target, render) {
  if (busy) return;
  if (target === "report") $("export").disabled = true;
  busy = true;
  put("notice", "Submitting…");
  put(target);
  availability();
  try {
    job = (await api(path, body)).id;
    $("cancel").hidden = false;
    let seen = 0,
      output = "";
    for (;;) {
      let j = await api("requests/" + job);
      for (let e of j.events)
        if (e.sequence > seen) {
          seen = e.sequence;
          if (e.kind === "fragment") output += e.data ?? "";
        }
      if (j.result) {
        const { status, data } = j.result;
        put(
          "notice",
          status.replaceAll("_", " ") +
            " · " +
            ms(j.events.at(-1).ns) +
            (j.external_unconfirmed ? " · external stop unconfirmed" : ""),
        );
        if (data?.error || !data) {
          put(
            target,
            box(status, el("p", data?.error || "No result available.")),
          );
          break;
        }
        render(data, status, j.events);
        $(target).append(details("Event history", j.events));
        break;
      }
      put("notice", "In progress · " + j.events.at(-1).kind);
      if (output) put(target, el("pre", output));
      await new Promise((r) => setTimeout(r, 180));
    }
  } catch (e) {
    error(e);
  } finally {
    job = null;
    busy = false;
    $("cancel").hidden = true;
    availability();
    refresh().catch(error);
  }
}
function graph(d) {
  let steps =
    d.trace?.steps ||
    d.graph?.nodes.map((node) => ({ node, status: "planned" })) ||
    [];
  put("nodes");
  put("node", el("p", "No graph recorded for this operation."));
  for (let { node: n, status, duration_ns: duration, reason } of steps) {
    let op =
      typeof n.op === "string" ? n.op : Object.entries(n.op).flat().join(" · ");
    const b = button(n.id + "  " + op, () =>
      put(
        "node",
        row("Operation", op),
        row("Depends on", n.inputs.join(", ") || "Root"),
        row("Output", n.output),
        row("Status", status),
        row("Duration", ms(duration)),
        row("Reason", reason),
        row("Graph operations", d.trace?.operations ?? d.schedule?.operations),
        row("Model calls", d.trace?.calls ?? d.schedule?.calls),
        row("Intermediate bytes", d.trace?.intermediate_bytes),
        details("Full execution record", d),
      ),
    );
    b.append(
      el("br"),
      el(
        "small",
        (n.inputs.length ? "← " + n.inputs.join(", ") + " · " : "") + status,
      ),
    );
    $("nodes").append(b);
  }
  if (steps.length) $("nodes").firstChild.click();
}
function task(d, status) {
  graph(d);
  const tr = d.trace,
    dec = tr?.decision || d.decision;
  const a = box(
    "Response",
    el(
      "pre",
      typeof d.output === "string"
        ? d.output
        : fmt(d.output ?? dec?.reason ?? status),
    ),
  );
  if (dec)
    a.append(
      row("Route", dec.intent + " · " + dec.policy),
      row("Decision", dec.reason),
      row("Routing", ms(tr?.routing_ns ?? d.routing_ns)),
      row("Model calls", tr?.calls ?? "Planned " + dec.expected_calls),
    );
  if (tr?.calls === 0 && status === "completed")
    a.append(el("p", "Completed locally without generation."));
  if (tr || d.graph) a.append(button("Inspect graph →", () => show("Graph")));
  for (let g of d.generations || [])
    a.append(
      row(
        "Prompt / generated tokens",
        (g.prompt_tokens ?? "—") + " / " + (g.generated_tokens ?? "—"),
      ),
      row("Generation", ms(g.generation_ns)),
      row("Peak", mib(g.peak_bytes)),
    );
  a.append(details("Structured result", d));
  put("taskout", a);
}
$("run").onclick = () => {
  let m = $("mode").value;
  submit(
    ["tool", "verified"].includes(m) ? "run" : m,
    {
      prompt: $("prompt").value,
      max_tokens: +$("cap").value,
      verified: m === "verified",
      deterministic_only: m === "tool",
    },
    "taskout",
    task,
  );
};
for (const action of ["search", "inspect", "ask"])
  $(action).onclick = () => {
    const ask = action === "ask";
    submit(
      ask ? "ask" : "search",
      {
        prompt: $("question").value,
        index: $("index").value,
        mode: $("ranking").value,
        policy: $("selector").value,
        verified: ask && $("checked").checked,
        recovery: ask && $("recover").checked,
      },
      "evidence",
      (d) => {
        graph(d);
        const o = d.output || {},
          c = o.context || {},
          ev = o.evidence || [];
        let a = box("Ranked candidates"),
          b = box(
            "Selected passages",
            row(
              "Evidence / prompt / available bytes",
              [c.cost?.evidence, c.cost?.prompt_bytes, c.cost?.available]
                .map((x) => x ?? "—")
                .join(" / "),
            ),
            row("Selection", ms(c.total_ns)),
            row("Policy", c.actual),
            row("Fallback", d.trace.advice?.fallback || "None recorded"),
            row(
              "Learned advice",
              d.trace.advice ? fmt(d.trace.advice) : "Not requested",
            ),
            row("Redundancy scoring", ms(c.redundancy_ns)),
          );
        for (let h of d.candidates) {
          const choice = c.decisions?.find((v) => v.id === h.id);
          a.append(
            row(
              "#" + h.rank + " · " + h.source,
              h.score.toFixed(4) +
                " · " +
                (ev.some((v) => v.chunk.id === h.id)
                  ? "Selected"
                  : "Excluded") +
                " · " +
                (choice?.reason || "—"),
            ),
          );
        }
        if (!d.candidates.length) a.append("No matches");
        for (let v of ev)
          b.append(
            el("b", v.citation + " " + v.chunk.path),
            el("p", v.chunk.text),
          );
        if (!ev.length) b.append("No passages supplied");
        if (ask)
          b.prepend(
            box(
              "Generated answer",
              el("p", o.generation?.answer ?? "No answer"),
              row("Calls", d.trace.calls),
              row("Verification", o.verification?.outcome ?? "Unavailable"),
              row("Citation syntax", o.verification?.syntax_valid),
              row("Cited support", o.verification?.cited_support),
              row(
                "Evidence recovery",
                o.recovery ? "Attempted" : "Not attempted",
              ),
              row("Additional calls", Math.max(0, d.trace.calls - 1)),
              el("small", "Factual correctness unknown"),
            ),
          );
        put(
          "evidence",
          ...(action === "inspect" ? [b, a] : [a, b]),
          details("Selection, redundancy and verification details", d),
        );
      },
    );
  };
$("verify").onclick = () => {
  try {
    let v = JSON.parse($("claim").value);
    submit("verify", v, "findings", (d) =>
      put(
        "findings",
        box(
          "Verification outcome",
          row("Contract", v.contract || "auto"),
          ...[
            "outcome",
            "disposition",
            "format_valid",
            "syntax_valid",
            "references_valid",
            "cited_support",
            "factual",
          ].map((k) => row(k.replaceAll("_", " "), d[k])),
          row("Recovery", "Off · 0 additional calls"),
          details("Findings and bindings", d),
        ),
      ),
    );
  } catch (e) {
    error(e);
  }
};
function benchmark(d) {
  summary = d;
  $("export").disabled = false;
  let job = el("select"),
    metric = el("select"),
    chart = el("div");
  job.setAttribute("aria-label", "Experiment");
  metric.setAttribute("aria-label", "Metric");
  const units = {
    decode_rate: "Aggregate generation · tokens/s",
    quality: "Primary score",
    ns: "Latency · ns",
    bytes: "Evidence · B",
    complete: "Coverage",
    tokens: "Generated tokens",
    r1: "Recall@1",
    r3: "Recall@3",
    r5: "Recall@5",
    ndcg10: "nDCG@10",
    prompt_tokens: "Prompt tokens",
    prompt_ns: "Prompt · ns",
    generation_ns: "Generation · ns",
    reused: "Reused tokens",
    calls: "Model calls",
  };
  function draw() {
    const r = d.results[job.value],
      arms = Object.entries(r.conditions),
      key = metric.value;
    chart.replaceChildren(
      row("Sampled peak", mib(r.peak_bytes)),
      row("Native model digest", r.model_digest?.slice(0, 16)),
      row("Dataset", d.datasets[job.value]?.slice(0, 16)),
    );
    if (!arms.length) {
      chart.append("Skipped");
      return;
    }
    if (!arms.some(([, v]) => v[key]?.mean != null)) {
      chart.append("No observations for this metric");
      return;
    }
    const max = Math.max(
      ...arms.map(([, v]) => Math.abs(v[key]?.mean ?? 0)),
      0.001,
    );
    for (let [name, v] of arms) {
      let stat = v[key],
        delta = v.paired?.[key]?.ci95;
      if (stat?.mean == null) continue;
      let p = el("progress");
      p.setAttribute("aria-label", name);
      p.max = max;
      p.value = Math.abs(stat.mean);
      chart.append(
        row(
          name +
            (r.frontier?.includes(name) ? " · frontier" : "") +
            (v.scored_calls != null ? " · " + v.scored_calls + " calls" : ""),
          stat.mean.toLocaleString("en", { maximumFractionDigits: 5 }) +
            " · n=" +
            stat.n,
        ),
        p,
      );
      if (delta)
        chart.append(
          el(
            "small",
            "Paired Δ 95% interval " +
              delta.map((x) => x.toPrecision(4)).join(" to "),
          ),
        );
      if (stat.median != null)
        chart.append(
          el(
            "p",
            "Median " + stat.median + " · P95 " + (stat.p95 ?? "unavailable"),
          ),
        );
      if (v.counts && Object.keys(v.counts).length) {
        const losses = details(
          name + " · evidence losses and fallbacks",
          v.counts,
        );
        for (const [stage, value] of Object.entries(v.counts)) {
          let bar = el("progress");
          bar.max = v.questions || 1;
          bar.value = value;
          bar.setAttribute("aria-label", stage);
          losses.append(row(stage, value), bar);
        }
        chart.append(losses);
      }
    }
  }
  job.onchange = () => {
    const r = d.results[job.value];
    metric.replaceChildren();
    for (let [k, label] of Object.entries(units))
      if (Object.values(r.conditions).some((v) => v[k]?.mean != null))
        metric.add(
          new Option(
            k === "quality" && job.value === "retrieval" ? "MRR@10" : label,
            k,
          ),
        );
    draw();
  };
  for (let k of Object.keys(d.results)) job.add(new Option(k, k));
  metric.onchange = draw;
  job.onchange();
  put(
    "report",
    box(
      d.id === "example"
        ? "Public example · audited snapshot"
        : "Local run · audit passed",
      row("Profile", d.profile),
      row("Condition records", d.audit.records),
      el(
        "p",
        "Bars show absolute mean magnitude. Questions are paired across arms. Small samples and shared scenarios limit generalization. Missing intervals are unavailable.",
      ),
      job,
      metric,
      chart,
      details("Aggregate measurements and provenance", d),
    ),
  );
}
$("audit").onclick = () =>
  submit("benchmarks/" + $("base").value + "/audit", {}, "report", benchmark);
$("compare").onclick = () =>
  submit(
    "benchmarks/compare",
    { baseline: $("base").value, candidate: $("other").value },
    "report",
    (d) =>
      put(
        "report",
        box(
          "Paired differences",
          ...Object.entries(d).map(([k, v]) =>
            details(k + " · Δ " + (v?.delta ?? "—"), v),
          ),
        ),
      ),
  );
$("export").onclick = () => {
  let a = el("a");
  a.href = URL.createObjectURL(
    new Blob([fmt(summary)], { type: "application/json" }),
  );
  a.download = "aether-summary.json";
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
};
init().catch(error);
