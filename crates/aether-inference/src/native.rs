use super::*;
use aether_core::Config;
use anyhow::{Context, ensure};
use llama_cpp_2::{
    context::{LlamaContext, params::LlamaContextParams},
    llama_backend::LlamaBackend,
    llama_batch::LlamaBatch,
    model::{LlamaChatMessage, LlamaModel, params::LlamaModelParams},
    sampling::LlamaSampler,
    token::LlamaToken,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::Read,
    sync::OnceLock,
    time::{Duration, Instant},
};

const VERSION: &str = "llama-cpp-2/0.1.161 cpu";
fn ns(t: Instant) -> u64 {
    t.elapsed().as_nanos() as u64
}
fn hash(s: &[u8]) -> String {
    format!("{:x}", Sha256::digest(s))
}
fn library() -> Result<&'static LlamaBackend> {
    static LIB: OnceLock<Result<LlamaBackend, String>> = OnceLock::new();
    LIB.get_or_init(|| {
        LlamaBackend::init()
            .map(|mut b| {
                b.void_logs();
                b
            })
            .map_err(|e| e.to_string())
    })
    .as_ref()
    .map_err(|e| anyhow::anyhow!("{e}"))
}

#[derive(Default)]
struct Session<'m> {
    ctx: Option<LlamaContext<'m>>,
    prefix: Vec<LlamaToken>,
    system: Option<String>,
    settings: Option<(u32, Option<u32>)>,
    allocations: u64,
}
self_cell::self_cell!(
    struct Loaded {
        owner: LlamaModel,
        #[not_covariant]
        dependent: Session,
    }
);

pub struct Native {
    c: Config,
    loaded: Option<Loaded>,
    model: Model,
    pub(super) info: Value,
}
fn snapshot() -> Snapshot {
    use sysinfo::{ProcessesToUpdate, System};
    let mut s = System::new();
    s.refresh_memory();
    let pid = sysinfo::Pid::from_u32(std::process::id());
    s.refresh_processes(ProcessesToUpdate::Some(&[pid]), true);
    Snapshot {
        available_bytes: Some(s.available_memory()),
        working_set_bytes: s.process(pid).map(|p| p.memory()),
        attribution: "complete",
    }
}
fn admit(c: &Config, extra: u64) -> Result<Snapshot> {
    let snap = snapshot();
    let available = snap.available_bytes.context("unknown memory")?;
    ensure!(
        available > extra && extra <= u64::from(c.runtime.memory_budget_mib) * 1048576,
        "insufficient available memory or model exceeds target budget"
    );
    let a = Admission::assess(
        c,
        Snapshot {
            available_bytes: Some(available - extra),
            working_set_bytes: snap.working_set_bytes.map(|x| x.saturating_add(extra)),
            attribution: "complete",
        },
    );
    ensure!(!a.denied, "native projected memory admission denied");
    if c.execution.memory_policy == aether_core::Policy::Warn && !a.warnings.is_empty() {
        eprintln!("native admission {:?}", a.warnings);
    }
    Ok(snap)
}
fn header(path: &str) -> Result<File> {
    ensure!(
        !path.trim().is_empty(),
        "supply a local GGUF with --model-path"
    );
    ensure!(
        !path.starts_with(r"\\") && !path.starts_with("//") && !path.contains("://"),
        "local GGUF files only"
    );
    let mut f = File::open(path).context("cannot open GGUF")?;
    ensure!(f.metadata()?.is_file(), "regular GGUF file required");
    let mut h = [0; 24];
    f.read_exact(&mut h).context("truncated GGUF")?;
    ensure!(
        &h[..4] == b"GGUF" && matches!(h[4..8], [2 | 3, 0, 0, 0]),
        "invalid or unsupported GGUF"
    );
    Ok(f)
}
impl Native {
    pub fn new(c: &Config) -> Result<Self> {
        let bytes = header(&c.native.model_path)?.metadata()?.len();
        Ok(Self {
            c: c.clone(),
            loaded: None,
            info: Value::Null,
            model: Model {
                remote_reported: false,
                name: c.inference.model.clone(),
                digest: None,
                family: None,
                parameter_size: None,
                quantization_level: None,
                stored_bytes: Some(bytes),
            },
        })
    }
    pub fn configure(&mut self, c: &Config) -> Result<()> {
        ensure!(
            c.inference.backend == "native"
                && c.native.model_path == self.c.native.model_path
                && c.inference.model == self.c.inference.model,
            "model changes require a fresh runtime"
        );
        let old = &self.c.native;
        let n = &c.native;
        if let Some(m) = &mut self.loaded {
            m.with_dependent_mut(|_, s| {
                if (old.batch_size, old.micro_batch_size, old.threads_batch)
                    != (n.batch_size, n.micro_batch_size, n.threads_batch)
                {
                    s.ctx = None;
                }
                if old.reuse_scope != n.reuse_scope || old.prefix_cache != n.prefix_cache {
                    s.prefix.clear();
                    if let Some(ctx) = &mut s.ctx {
                        ctx.clear_kv_cache()
                    }
                }
            });
        }
        self.c = c.clone();
        Ok(())
    }
    pub fn load(&mut self, end: Instant, cancel: &Cancellation) -> Result<Metadata> {
        let check = || {
            ensure!(
                !cancel.requested() && Instant::now() < end,
                "model discovery cancelled or timed out"
            );
            Ok::<_, anyhow::Error>(())
        };
        check()?;
        if self.loaded.is_none() {
            let path = &self.c.native.model_path;
            let before = admit(&self.c, self.model.stored_bytes.unwrap())?;
            let t = Instant::now();
            let mut file = header(path)?;
            ensure!(
                Some(file.metadata()?.len()) == self.model.stored_bytes,
                "GGUF size changed"
            );
            let mut digest = Sha256::new();

            use std::io::{Seek, SeekFrom};
            file.seek(SeekFrom::Start(0))?;
            let mut buf = vec![0; 1024 * 1024];
            loop {
                check()?;
                let n = file.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                digest.update(&buf[..n]);
            }
            let sha = format!("{:x}", digest.finalize());
            if let Some(name) = std::path::Path::new(path)
                .file_name()
                .and_then(|s| s.to_str())
                .and_then(|s| s.strip_prefix("sha256-"))
            {
                ensure!(name == sha, "GGUF blob digest mismatch");
            }
            let fingerprint_ns = ns(t);
            let t = Instant::now();
            let lib = library()?;
            let init = ns(t);
            check()?;
            let t = Instant::now();
            let model = LlamaModel::load_from_file(
                lib,
                path,
                &LlamaModelParams::default().with_n_gpu_layers(0),
            )
            .context("GGUF load failed or architecture unsupported")?;
            let load = ns(t);
            check()?;
            let get = |k| model.meta_val_str(k).ok();
            ensure!(
                get("general.architecture").as_deref() == Some("llama") && model.n_head() > 0,
                "unsupported architecture, require llama"
            );
            let template = model.chat_template(None).context("missing chat template")?;
            let tmpl = template.to_str()?;
            ensure!(
                tmpl.contains("<|start_header_id|>") && tmpl.contains("<|eot_id|>"),
                "unsupported template, require Llama 3 chat"
            );
            let v = model.vocab();
            self.model.digest = Some(sha.clone());
            self.model.family = get("general.architecture");
            self.model.parameter_size = get("general.size_label");
            self.model.quantization_level = get("general.file_type").map(|x| {
                if x == "15" {
                    "Q4_K_M".into()
                } else {
                    format!("gguf:{x}")
                }
            });
            self.info = json!({"binding":VERSION,"sys_version":"0.1.161","llama_cpp":"d81235049384534c167caea52b85a694f6103d14","model_load_count":1,"sha256":sha,"metadata":self.model,"name":get("general.name"),"file_type":get("general.file_type"),"layers":model.n_layer(),"embedding":model.n_embd(),"heads":model.n_head(),"kv_heads":model.n_head_kv(),"train_context":model.n_ctx_train(),"tokenizer":get("tokenizer.ggml.model"),"pre":get("tokenizer.ggml.pre"),"vocab":v.n_tokens(),"bos":v.bos().0,"eos":v.eos().0,"eot":v.eot().0,"add_bos":v.should_add_bos(),"add_eos":v.should_add_eos(),"template_sha256":hash(tmpl.as_bytes()),"fingerprint_ns":fingerprint_ns,"library_acquire_ns":init,"model_load_ns":load,"before_load":before,"after_load":snapshot()});
            self.loaded = Some(Loaded::new(model, |_| Session::default()));
        }
        Ok(Metadata {
            version: VERSION.into(),
            model: self.model.clone(),
        })
    }
}
impl Backend for Native {
    fn invalidate(&mut self) {
        if let Some(l) = &mut self.loaded {
            l.with_dependent_mut(|_, s| {
                s.prefix.clear();
                s.system = None;
                s.ctx = None;
            })
        }
    }

    fn health_check(&self) -> Result<String> {
        Ok(VERSION.into())
    }
    fn list_models(&self) -> Result<Vec<Model>> {
        Ok(vec![self.model.clone()])
    }
    fn backend_metadata(&mut self) -> Result<Metadata> {
        self.load(
            Instant::now() + Duration::from_secs(self.c.runtime.request_timeout_seconds),
            &Cancellation::default(),
        )
    }
    fn residency(&self) -> Residency {
        Residency {
            state: if self.loaded.is_some() {
                "loaded"
            } else {
                "unloaded"
            },
            size_vram_bytes: None,
            observation_error: None,
            digest_conflict: None,
        }
    }
    fn generate(&mut self, q: &Request<'_>) -> Result<Response> {
        let mut sink = |_: Event<'_>| Ok(());
        let mut d = Delivery::new(
            &q.id,
            false,
            Cancellation::default(),
            Instant::now() + Duration::from_secs(self.c.runtime.request_timeout_seconds),
            &mut sink,
        );
        self.controlled(q, &mut d)
    }
    fn controlled(&mut self, q: &Request<'_>, d: &mut Delivery<'_>) -> Result<Response> {
        let t = Instant::now();
        let cold = self.loaded.is_none();
        self.load(d.deadline, &d.cancel)?;
        self.loaded.as_mut().unwrap().with_dependent_mut(|m, s| {
            let result = run(m, s, &self.c, q, d);
            if result.is_err() {
                s.ctx = None;
                s.prefix.clear();
            }
            let (text, reason, mut timings) = result?;
            timings.native.as_mut().unwrap()["initialization"] = self.info.clone();
            timings.load_duration_ns = cold.then(|| self.info["model_load_ns"].as_u64()).flatten();
            let wall = ns(t);
            timings.total_duration_ns = Some(wall);
            if let Some(data) = &mut timings.native {
                data["end_to_end_visible_tokens_s"] = json!(
                    data["nonempty_piece_tokens"]
                        .as_f64()
                        .map(|n| n * 1e9 / wall as f64)
                );
            }
            Ok(Response {
                request_id: q.id.clone(),
                model: self.model.name.clone(),
                text,
                done: true,
                done_reason: Some(reason.into()),
                timings,
                client_wall_ns: ns(t),
                backend_version: VERSION.into(),
            })
        })
    }
}

fn append(bytes: &mut Vec<u8>, piece: &[u8]) -> Result<String> {
    bytes.extend_from_slice(piece);
    let end = match std::str::from_utf8(bytes) {
        Ok(s) => s.len(),
        Err(e) if e.error_len().is_none() => e.valid_up_to(),
        Err(e) => return Err(e.into()),
    };
    Ok(String::from_utf8(bytes.drain(..end).collect())?)
}
fn common(a: &[LlamaToken], b: &[LlamaToken]) -> usize {
    a.iter()
        .zip(b)
        .take_while(|(x, y)| x == y)
        .count()
        .min(b.len().saturating_sub(1))
}
fn run<'m>(
    m: &'m LlamaModel,
    s: &mut Session<'m>,
    c: &Config,
    q: &Request<'_>,
    d: &mut Delivery<'_>,
) -> Result<(String, &'static str, Timings)> {
    d.check()?;
    let i = &q.settings;
    let n = &c.native;
    ensure!(
        i.backend == "native" && i.temperature == 0. && i.num_gpu == 0 && i.max_output_tokens > 0,
        "require native greedy CPU settings"
    );
    let t = Instant::now();
    let mut chat = vec![];
    for (role, text) in [("system", q.system), ("user", Some(q.prompt))] {
        if let Some(text) = text {
            ensure!(!text.contains("<|"), "reserved chat delimiter in input");
            chat.push(LlamaChatMessage::new(role.into(), text.into())?);
        }
    }
    let rendered = m.apply_chat_template(&m.chat_template(None)?, &chat, true)?;
    ensure!(
        rendered
            .trim_end()
            .ends_with("<|start_header_id|>assistant<|end_header_id|>"),
        "unsupported assistant marker"
    );
    let template_ns = ns(t);
    let t = Instant::now();
    let v = m.vocab();
    let mut input = v.tokenize(rendered.as_bytes(), false, true);
    if v.should_add_bos() && input.first() != Some(&v.bos()) {
        input.insert(0, v.bos())
    }
    ensure!(
        input.iter().filter(|x| **x == v.bos()).count() == usize::from(v.should_add_bos()),
        "unexpected BOS"
    );
    let tokenize_ns = ns(t);
    let cap = i.context_length;
    ensure!(
        cap <= m.n_ctx_train() && input.len() + i.max_output_tokens as usize <= cap as usize,
        "context overflow: {} prompt + {} reserved, capacity {cap}, trained {}",
        input.len(),
        i.max_output_tokens,
        m.n_ctx_train()
    );
    let settings = (cap, i.num_thread);
    let recreate = s.ctx.is_none() || s.settings != Some(settings);
    let mut params = LlamaContextParams::default()
        .with_n_ctx(std::num::NonZeroU32::new(cap))
        .with_n_batch(n.batch_size)
        .with_n_ubatch(n.micro_batch_size)
        .with_offload_kqv(false);
    if let Some(count) = i.num_thread {
        params = params.with_n_threads(count as i32)
    }
    if let Some(count) = n.threads_batch {
        params = params.with_n_threads_batch(count as i32)
    }
    let threads = [params.n_threads(), params.n_threads_batch()];
    let kv_per_token = 4
        * u64::from(m.n_layer())
        * u64::from(m.n_head_kv())
        * (m.n_embd() as u64 / u64::from(m.n_head()));
    let mut context_ns = None;
    let mut before_context = None;
    if recreate {
        s.ctx = None;
        s.prefix.clear();
        d.check()?;
        before_context = Some(admit(c, kv_per_token * u64::from(cap))?);
        let t = Instant::now();
        s.ctx = Some(m.new_context(library()?, params)?);
        context_ns = Some(ns(t));
        s.settings = Some(settings);
        s.allocations += 1;
    }
    let ctx = s.ctx.as_mut().unwrap();
    let after_context = snapshot();
    let t = Instant::now();
    let mut reused = if n.prefix_cache && q.system == s.system.as_deref() {
        common(&s.prefix, &input)
    } else {
        0
    };
    s.prefix.clear();
    if reused == 0 || !ctx.clear_kv_cache_seq(Some(0), Some(reused as u32), None)? {
        ctx.clear_kv_cache();
        reused = 0;
    }
    let maintenance = ns(t);
    let size = n.batch_size.min(ctx.n_batch()) as usize;
    let mut batch = LlamaBatch::new(size, 1);
    let t = Instant::now();
    let mut pos = reused;
    let mut batches = 0;
    for chunk in input[reused..].chunks(size) {
        d.check()?;
        batch.clear();
        for token in chunk {
            batch.add(*token, pos as i32, &[0], pos + 1 == input.len())?;
            pos += 1;
        }
        ctx.decode(&mut batch)?;
        ctx.synchronize();
        batches += 1;
    }
    let prefill = ns(t);
    let after_prompt = snapshot();
    let mut sampler = LlamaSampler::greedy();
    let mut text = String::new();
    let mut token_hash = Sha256::new();
    let mut bytes = vec![];
    let (mut sampled, mut evaluated, mut visible) = (0u64, 0u64, 0u64);
    let (mut sampling, mut decode, mut detok, mut delivery) = (0, 0, 0, 0);
    let mut first = None;
    let mut first_visible = None;
    let generation = Instant::now();
    let reason = loop {
        d.check()?;
        let t = Instant::now();
        let token = sampler.sample(ctx, -1);
        sampling += ns(t);
        sampled += 1;
        token_hash.update(token.0.to_le_bytes());
        first.get_or_insert_with(|| d.elapsed());
        if v.is_eog(token) {
            break "stop";
        }
        let t = Instant::now();
        let piece = v.token_to_piece(token, false, None);
        let delta = append(&mut bytes, &piece)?;
        visible += u64::from(!piece.is_empty());
        detok += ns(t);
        if !delta.is_empty() {
            first_visible.get_or_insert_with(|| d.elapsed());
            text.push_str(&delta);
            if d.stream {
                let t = Instant::now();
                d.content(&delta).context("native consumer failure")?;
                delivery += ns(t);
            }
        }
        if sampled == u64::from(i.max_output_tokens) {
            break "length";
        }
        d.check()?;
        batch.clear();
        batch.add(token, pos as i32, &[0], true)?;
        let t = Instant::now();
        ctx.decode(&mut batch)?;
        ctx.synchronize();
        decode += ns(t);
        evaluated += 1;
        pos += 1;
    };
    let elapsed = ns(generation);
    d.check()?;
    ensure!(
        bytes.is_empty() || reason == "length",
        "incomplete UTF-8 at end of generation"
    );
    let count = input.len();
    let t = Instant::now();
    if n.prefix_cache {
        ensure!(
            ctx.clear_kv_cache_seq(Some(0), Some(count as u32), None)?,
            "failed to remove continuation"
        );
        s.prefix = input;
        s.system = q.system.map(str::to_owned);
    } else {
        ctx.clear_kv_cache();
    }
    let cleanup = ns(t);
    let details = json!({
    "logical_sha256":hash(&serde_json::to_vec(&(q.system,q.prompt))?),"rendered_sha256":hash(rendered.as_bytes()),
    "template_ns":template_ns,"tokenize_ns":tokenize_ns,"context_ns":context_ns,"context_allocations":s.allocations,
    "cpu_policy":c.cpu_policy(),"requested_threads":[i.num_thread,n.threads_batch],"parameter_threads":threads,"observed_threads":null,
    "context":ctx.n_ctx(),"kv_f16_estimate_bytes":kv_per_token*u64::from(ctx.n_ctx()),"batch":ctx.n_batch(),"micro_batch":ctx.n_ubatch(),
    "before_context":before_context,"after_context":after_context,"after_prompt":after_prompt,"after_generation":snapshot(),
    "cache_enabled":n.prefix_cache,"cache_prepare_ns":maintenance,"cache_cleanup_ns":cleanup,"reused":reused,"logical_tokens":count,"batches":batches,
    "sampled_sha256":format!("{:x}",token_hash.finalize()),"first_sample_ns":first,"first_visible_ns":first_visible,"sampled":sampled,"evaluated_output":evaluated,"nonempty_piece_tokens":visible,"eog":reason=="stop","unfinished_utf8_bytes":bytes.len(),
    "visible_tokens_s":(elapsed>0).then(||visible as f64*1e9/elapsed as f64),"sampling_ns":sampling,"decode_ns":decode,"detokenize_ns":detok,"consumer_ns":delivery,
    "decode_tokens_s":(decode>0).then(||evaluated as f64*1e9/decode as f64)
    });
    Ok((
        text,
        reason,
        Timings {
            native: Some(details),
            prompt_eval_count: Some((count - reused) as u64),
            prompt_eval_duration_ns: Some(prefill),
            eval_count: Some(sampled),
            eval_duration_ns: Some(elapsed),
            ..Default::default()
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn split_utf8() -> Result<()> {
        for word in [
            "ASCII",
            "Grüße",
            "España",
            "Αθήνα",
            "東京",
            "שלום",
            "😀",
            r#"{"x":2}"#,
        ] {
            let mut pending = vec![];
            let mut out = String::new();
            for b in word.as_bytes() {
                out.push_str(&append(&mut pending, &[*b])?);
            }
            assert_eq!(out, word);
            assert!(pending.is_empty());
        }
        assert!(append(&mut vec![], &[255]).is_err());
        Ok(())
    }
    #[test]
    fn prefix_is_bounded() {
        let a = [1, 2, 3].map(LlamaToken);
        assert_eq!(common(&a, &a), 2);
        assert_eq!(common(&a, &a[..2]), 1);
        assert_eq!(common(&a, &a[1..]), 0);
        assert_eq!(common(&a, &[LlamaToken(1), LlamaToken(4)]), 1);
    }
    #[test]
    fn invalid_model() {
        assert!(header("").is_err());
        assert!(header("Cargo.toml").is_err());
    }
    #[test]
    #[ignore = "release only; requires explicit AETHER_NATIVE_MODEL_PATH"]
    fn local_gguf() -> Result<()> {
        ensure!(!cfg!(debug_assertions), "release only");
        let (mut c, _) = Config::load(
            None,
            |k| {
                (k == "AETHER_NATIVE_MODEL_PATH")
                    .then(|| std::env::var(k).ok())
                    .flatten()
            },
            &[
                ("inference.backend", "native".into()),
                ("inference.base_url", "http://127.0.0.1:1".into()),
                ("inference.max_output_tokens", "16".into()),
                ("inference.num_thread", "4".into()),
                ("native.threads_batch", "8".into()),
            ],
            false,
        )?;
        let mut b = Native::new(&c)?;
        let meta = b.backend_metadata()?;
        assert_eq!(meta.model.digest, b.backend_metadata()?.model.digest);
        let q = Request::new(
            &c.inference,
            "What is 2 + 2? Answer with the digit only.",
            Some("Be concise."),
        );
        let a = b.generate(&q)?;
        eprintln!(
            "{} output_sha256={} {:?}",
            b.info,
            hash(a.text.as_bytes()),
            a.text
        );
        assert_eq!(a.text.trim(), "4");
        assert_eq!(a.done_reason.as_deref(), Some("stop"));
        for mode in 0..3 {
            let cancel = Cancellation::default();
            let mut stream = String::new();
            let mut terminals = 0;
            let out = InferenceEngine::new(&mut b, &c, 1, 16)?.execute(
                &q,
                true,
                snapshot(),
                cancel.clone(),
                &mut |e| {
                    match e.kind {
                        Kind::ContentDelta { content } => {
                            stream.push_str(content);
                            if mode == 1 {
                                cancel.cancel()
                            }
                            if mode == 2 {
                                anyhow::bail!("broken sink")
                            }
                        }
                        Kind::Terminal { .. } => terminals += 1,
                        _ => (),
                    }
                    Ok(())
                },
            )?;
            assert_eq!(terminals, 1);
            assert_eq!(
                out.execution.state,
                [State::Completed, State::Cancelled, State::Failed][mode]
            );
            if mode == 0 {
                assert_eq!(a.text, stream);
                let streamed = out.response.unwrap();
                assert_eq!(a.text, streamed.text);
                assert_eq!(
                    a.timings.native.as_ref().unwrap()["sampled_sha256"],
                    streamed.timings.native.unwrap()["sampled_sha256"]
                );
            }
        }
        let mut one = Request::new(
            &c.inference,
            "Grüße España Αθήνα 東京 שלום {\"x\":2} [S1] 3 × 8",
            None,
        );
        one.settings.max_output_tokens = 1;
        let x = b.generate(&one)?;
        assert_eq!(x.timings.eval_count, Some(1));
        assert_eq!(x.done_reason.as_deref(), Some("length"));
        one.settings.context_length = 8;
        assert!(b.generate(&one).is_err());
        assert_eq!(a.text, b.generate(&q)?.text);
        c.native.prefix_cache = true;
        c.native.reuse_scope = "test".into();
        b.configure(&c)?;
        for reuse in [false, true] {
            let x = b.generate(&q)?;
            assert_eq!(a.text, x.text);
            assert_eq!(
                x.timings.native.unwrap()["reused"].as_u64().unwrap() > 0,
                reuse
            );
        }
        c.native.reuse_scope = "changed".into();
        b.configure(&c)?;
        assert_eq!(b.generate(&q)?.timings.native.unwrap()["reused"], 0);
        Ok(())
    }
}
