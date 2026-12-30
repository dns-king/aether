# Local native inference

Ollama remains the default. The optional `native-llama` feature links the C++ CPU implementation of [llama.cpp](https://github.com/ggml-org/llama.cpp/tree/d81235049384534c167caea52b85a694f6103d14) through [llama-cpp-2](https://docs.rs/llama-cpp-2/0.1.161/llama_cpp_2/) and llama-cpp-sys-2 0.1.161. The binding's default features are disabled. AETHER owns orchestration, resource checks and delivery. llama.cpp supplies tensor operations, model execution and tokenization.

## Windows setup

Use stable Rust for x86_64-pc-windows-msvc, Visual Studio C++ Build Tools, the Windows SDK, CMake and libclang for bindgen. LIBCLANG_PATH should name the folder containing libclang.dll. One local option for a development shell with Python is below. Python is unnecessary for inference. Prepare Cargo sources while online, including the pinned VECTRA source if absent from Cargo's cache.

```powershell
python -m pip install --target target/llvm libclang==18.1.1
$env:LIBCLANG_PATH = "$PWD\target\llvm\clang\native"
cargo fetch --locked
cargo build -p aether-cli --release --locked --offline --features native-llama
$a = '.\target\release\aether.exe'
$env:AETHER_NATIVE_MODEL_PATH = (Resolve-Path '.\models\instruct.gguf').Path
& $a backends list
& $a model inspect
& $a doctor --backend native
& $a infer --backend native --threads 4 --threads-batch 8 --stream --jsonl 'What is 2 + 2?'
cargo test --workspace --all-features --release --locked --offline local_gguf -- --ignored --nocapture
```

For embeddings too, build with `--features native-llama,semantic-search`. The two features are independent. Quantized binaries compiled for AVX2 require a compatible CPU. Local compilation used MSVC 19.51.36260, linker 14.51.36260, SDK 10.0.26100.0, CMake 4.5.0-rc1 and Rust 1.100.0. CMake release flags included /O2 /Ob2 /DNDEBUG. AVX and AVX2 were on, OpenMP, CUDA, Vulkan and GGML_NATIVE off.

## Model contract

Select a trusted regular local GGUF v2 or v3 with `--model-path`, `native.model_path` in TOML or the environment variable above. A read-only model layer can be selected directly. Never edit managed blobs. A sha256-prefixed blob name must agree with the computed file hash. The Ollama tag is a display label in native mode. Inspect the model name, file digest, dimensions and template hash for identity. An Ollama manifest covers additional layers and has a separate digest.

Support is restricted to Llama architecture with an embedded Llama 3 header and end-of-turn template. llama.cpp's compatible formatter renders optional system, user and assistant turns. This is text chat without tools. Arbitrary Jinja execution, other template families, raw completion, embedded special delimiters and nonzero temperatures are unsupported. The tokenizer parses special markers and adds the configured BOS once. Greedy selection ignores the seed. Input plus the full generation allowance must fit the requested context and training limit.

## Lifetime and accounting

Each runtime loads one model. A safe self_cell holds its borrowing context. A settings change can rebuild that context. A separate CLI process starts afresh. The process-wide library handle holds no request history. Discovery hashes the file and checks projected headroom before loading. The engine checks admission again at dispatch. A context check uses estimated F16 KV storage. These projections cannot guarantee future free RAM.

Prompt batches submit sequence zero at consecutive positions with logits on the final token. Each sampled token consumes one reserved unit including EOG. Only continuing tokens go back through the decoder. Streaming buffers incomplete UTF-8 and emits valid text only. A length stop records any unfinished bytes. Event counts, nonempty token pieces and samples can differ. Errors invalidate context state. Cancellation is cooperative between hash blocks, native calls, prompt batches, tokens and deliveries. A model load, native kernel or synchronous consumer can delay interruption. Partial output is incomplete.

The ordinary path clears KV state. The [CPU studies](cpu-scheduling.md) describe opt-in prefix reuse. Keep raw records private. Configurations may include local paths and responses may contain source content.
