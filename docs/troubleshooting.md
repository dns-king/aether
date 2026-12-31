# Troubleshooting

| Symptom | Check |
|---|---|
| Address in use | Choose `aether serve --port 0` and open the newly printed address. |
| Tab did not open | Use `--no-browser` and paste the exact numeric loopback URL. |
| Unauthorized or forbidden | Reload after restart. Avoid localhost aliases, proxies and cross-origin pages. Create a new API session. |
| Model unavailable | Run `aether models list` for Ollama. Check the exact local tag. Native needs a feature build and an explicit compatible local file. The calculator and example search still work. |
| Memory pressure | Check available physical memory separately from the sampled AETHER working set. Reduce workloads. Use `--memory-policy reject` for enforcement. |
| No user indexes | Use [explicit indexing](retrieval.md) and pass the same `--index-dir` when serving. No automatic ingestion occurs. |
| Dense search fails | Check the model snapshot and index fingerprint. The bundled corpus is lexical. Learned selection also requires lexical ranking and `--policy-artifact`. |
| Empty benchmark list | Point `--output` at the immediate parent of suite directories, then reload. Older benchmark formats remain accessible via CLI and files. |
| Failed comparison | Audit each run from the CLI, check model and workload identities and preserve partial directories. |
| Busy or cancelled | Wait for the worker to finish. Cancelling an Ollama request does not establish server-side termination. Check Ollama before restarting AETHER. |
| DLL or build error | Confirm x64 Windows and the x64 Visual C++ Redistributable for VCRUNTIME140.dll. Optional native tools and model files are separate from the standard package. |
