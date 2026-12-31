# AETHER 0.1.0 · Windows x64 release

The initial package includes the local API, embedded dashboard, CLI, offline examples, OpenAPI, configuration, license texts and documentation. No model or external runtime ships with it. Read the [release notes](../CHANGELOG.md). This is a local evaluation build with no multi-user or availability guarantees.

## Build and package

Use PowerShell 7 on 64-bit Windows, Git, stable Rust for x86_64-pc-windows-msvc, Visual Studio C++ Build Tools and the Windows SDK. Run in the repository root. Fetch once with connectivity. Use the committed lockfile and the same Rust and PowerShell toolchain to reproduce a package.

```powershell
cargo fetch --locked
cargo build -p aether-cli --release --locked --offline
pwsh -File .\scripts\package.ps1
```

The script remaps local Rust source paths before packaging. The script prints a new ZIP path beneath `target/packages`. Its sibling `.zip.sha256` covers the archive. The internal `SHA256SUMS` covers the executable. Compare hashes using `Get-FileHash -Algorithm SHA256`. Entries use sorted paths and normalized timestamps. Different toolchains, build paths and compression libraries can change bytes. Verify the included third-party inventory and source license texts before distribution. The checksums alone do not authenticate a publisher.

Extract into a new directory. Run `.\aether.exe --version`, then `.\aether.exe serve --no-browser`. Open the printed address and follow the [offline walkthrough](quickstart.md). The executable imports Windows system libraries, Universal CRT and VCRUNTIME140.dll. The target machine needs the x64 Microsoft Visual C++ runtime. No application install, firewall change, administrator privileges, Node, Python or container is required. Ctrl+C stops the listener.

## Build variants

| Cargo flags | Server | Optional capabilities |
|---|---|---|
| default | Yes | Local Ollama adapter and lexical search |
| `--no-default-features` | No | CLI-only |
| `--features semantic-search` | Yes | Pinned VECTRA adapter with user-supplied embeddings |
| `--features native-llama` | Yes | In-process GGUF inference |
| `--features native-llama,semantic-search` | Yes | Both optional adapters |

Append the selected flags to the Cargo build command. For semantic indexes, see [embedding requirements](retrieval.md). Native compilation also needs CMake and libclang, as described in [native setup](native-inference.md). Use `--backend native --model-path <local-gguf>` only with a compatible build. Keep model acquisition separate. The default build adds Axum, axum-core, httpdate, matchit and serde_path_to_error to the lockfile. The HTTP stack reuses Tokio already present in the inference dependency tree.

## Validation

```powershell
cargo fmt --all -- --check
cargo check --workspace --all-targets --locked --offline
cargo clippy --workspace --all-targets --locked --offline -- -D warnings
cargo test --workspace --locked --offline
cargo test --workspace --release --locked --offline
```

Run [smoke and comparison checks](reproducibility.md) with separate directories. Ordinary tests use local fixtures and mocks. Do not distribute journals, user configuration, local indexes or captured model outputs.

### Optional UI regression

The developer-only browser test uses an installed Microsoft Edge and Playwright Core. Install the test tool once in an ignored directory. The runtime itself has no Node dependency.

```powershell
npm.cmd install --prefix target/ui10 --ignore-scripts --no-audit --no-fund playwright-core
node scripts/dashboard-test.cjs target/release/aether.exe
```

The test uses a deliberately unavailable inference port, visits all six views, checks the offline demo, downloads an aggregate summary, tests untrusted display data and checks page width at 390, 768 and 1366 pixels. It captures screenshots under `target/ui10`.
