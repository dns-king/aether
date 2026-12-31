# Local API v1

Start `aether serve --no-browser` and use the exact printed origin. The default is `http://127.0.0.1:8181`. Read the [OpenAPI file](../apps/aether-cli/src/web/openapi.json) or open `/openapi.json` on the local server. All paths below start with `/api/v1`. JSON requests use UTF-8 and `Content-Type: application/json`. Query parameters are disabled.

## PowerShell session

```powershell
$api = 'http://127.0.0.1:8181/api/v1'
$session = Invoke-RestMethod -Method Post -Uri "$api/session" -Headers @{'X-Aether'='local'}
$auth = @{Authorization="Bearer $($session.token)"}
Invoke-RestMethod "$api/health" -Headers $auth
$job = Invoke-RestMethod "$api/run" -Method Post -Headers $auth -ContentType 'application/json' -Body '{"prompt":"Calculate (25 + 5) / 3","deterministic_only":true}'
do {
    Start-Sleep -Milliseconds 200
    $state = Invoke-RestMethod "$api/requests/$($job.id)" -Headers $auth
} until ($state.result)
$state.result | ConvertTo-Json -Depth 12
```

Health returns `{"ready":true,"version":"0.1.0"}`. A job returns HTTP 202 with an `id`. The example completes with `result.status` equal to `completed` and `result.data.output` equal to 10. Execution details such as `trace` and `generations` are diagnostic and can evolve. A null result is pending. HTTP 200 on a status read only confirms retrieval of the record.

| Method | Path | Behavior |
|---|---|---|
| POST | `/session` | Same-origin bootstrap using the custom header above. All other endpoints require the bearer token. |
| GET | `/health`, `/capabilities`, `/models`, `/system`, `/config` | Readiness, compiled features, cached availability for the selected model, resource samples and recent state, read-only settings |
| POST | `/route`, `/plan`, `/run` | Text prompt and optional `deterministic_only`. Run also accepts `verified`. Route and plan never generate. |
| POST | `/infer` | Direct generation with a prompt |
| GET | `/requests/{id}`, `/requests/{id}/events` | Result and events, or events and terminal flag |
| POST | `/requests/{id}/cancel` | Cooperative cancellation. Poll for terminal confirmation. |
| GET | `/indexes` | Logical corpus names including `example` |
| POST | `/search`, `/ask` | Prompt, index, mode and policy. Ask accepts `verified` and optional `recovery` for a single evidence expansion. No automatic regeneration. |
| POST | `/verify` | [Structured candidate](verification.md) |
| GET | `/benchmarks` | Direct suite directories in configured output root plus the frozen example |
| GET | `/benchmarks/{id}` | Queue audit and summary |
| POST | `/benchmarks/{id}/audit` | Same read-only validation. The bundled example carries its original audit receipt. |
| POST | `/benchmarks/compare` | Two distinct local run IDs as `baseline` and `candidate`. Both must pass audit and compatibility checks. |

Use `{"prompt":"Which port does Aria T0 use?","index":"example","mode":"lexical","policy":"mmr"}` for search. The optional `max_tokens` field can only lower the configured output cap. Each text prompt is limited to 8192 UTF-8 bytes. Job JSON bodies are limited to 64 KiB, results to 1 MiB, history to 24 jobs and events to the latest 96 per job. Oversized event payloads become null. Poll during active jobs and deduplicate by sequence. Sequence gaps indicate lost events. Trace-based events are reported after execution and their delivery order is distinct from individual step timings. Server generations use incremental backend delivery. Disconnecting a viewer does not cancel the job.

Responses carry `X-Request-Id` and `X-Handler-Ns`. Job time includes queue delay. The terminal event includes elapsed nanoseconds. Look for rejected, resource_denied, failed, cancelled, timed_out, unavailable, truncated, partial, verification_rejected or output_limit in addition to completed. Inspect the verification report even on completion. Error envelopes include `error` and `id`. The server reports bad requests, unauthorized sessions, forbidden origins, missing jobs, wrong methods, body timeouts, oversized bodies, wrong media types, invalid fields and queue saturation with 400, 401, 403, 404, 405, 408, 413, 415, 422 and 429 respectively. Recheck the backend after an uncertain external stop. See [security](security.md).
