# Five-minute offline walkthrough

Use 64-bit Windows with the x64 Visual C++ runtime. Extract the entire ZIP and open PowerShell in the directory with the executable. For a source build, substitute `.\target\release\aether.exe` after following the [build guide](release.md).

```powershell
.\aether.exe serve --port 8181
```

1. Open the printed address. Overview distinguishes machine RAM, AETHER and candidate Ollama processes. An unavailable model is fine.
2. Open Playground. Run the initial expression. The output should be 10 with zero model calls.
3. Open Graph. Inspect the input, arithmetic and validation nodes. Choose the mean-and-explanation example in Playground with Plan only to see a model-dependent graph without invoking it.
4. In Retrieval, keep `example` and lexical ranking. Inspect the evidence for Aria T0. Compare the radio entry for 310 against the neighbouring T0A entry for 827.
5. In Verification, verify the example. Change the claimed port to 999 and check the rejection.
6. In Benchmarks, inspect the public example. Switch from context utility to retrieval quality. The example measures synthetic fixtures on an earlier build.
7. Stop with Ctrl+C. Use `.\aether.exe run 'Compute the median of [4, 8, 12]' --deterministic-only` to verify the CLI independently.

To record private local examples, run `.\aether.exe suite run --profile smoke` twice before launching the dashboard. Select different runs for a paired comparison. These runs need no weights. Keep the output directory private.
