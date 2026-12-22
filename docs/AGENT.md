# Agent Contract — CLI `--json` + Live IPC (No MCP)

Status: **Implemented (Phase 3 complete)**. Every part of Kastro's live canvas, scenes, sources, effects, audio, video, output, destinations, and streaming/recording control can be parameterized by AI agents through `kastro` CLI `--json` commands and the PowerShell wrappers in `scripts/agent/`.

## Design & Security Rules

- **Single surface:** CLI commands on `kastro` with `--json` + thin wrappers in `scripts/agent/*.ps1`. No MCP, no HTTP API.
- **Live GUI sync + offline fallback:**
  - While Kastro GUI is open, it runs an authenticated loopback NDJSON IPC server (`127.0.0.1:0` + per-session 256-bit token in `agent.endpoint.json`). CLI commands execute live on the GUI/Engine thread, update the canvas immediately, save `config.json` atomically (`normalize()` + `save_seq`), and display an action badge in the top bar.
  - When Kastro GUI is closed, configuration and canvas commands still work offline against `config.json`; live-only commands (`stream`, `record`) return exit code `5` (`owner_not_running`).
- **Deterministic JSON & exit codes:** stdout emits exactly one JSON object when `--json` is passed:
  - `0` ok (idempotent)
  - `1` runtime/IO error
  - `2` invalid usage / rejected `--key` flag
  - `3` entity not found
  - `4` preflight confirmation required (`--confirm-preflight`)
  - `5` live GUI owner not running
  - `6` stream/record operational failure
  - `124` `--WaitSeconds` timeout in `start-stream.ps1`
- **Mandatory redaction:** responses, `config show`, and `logs tail` never contain stream keys or OAuth tokens — only `key_present` and `key_len`. Passing `--key` as a CLI argument is rejected; use `--key-env <VAR>` or `--key-stdin`.

## Self-Discovery

```powershell
kastro schema --json
```

Returns a machine-readable catalog of commands, flags, enums, and exit codes. `kastro --selftest` is a human diagnostic and is not part of it.

## Command Reference (`--json` everywhere)

| Area | Commands |
|---|---|
| Status & diagnostics | `status`, `schema`, `preflight`, `config show`, `devices list`, `logs tail [--lines N]` |
| Stream & record (live) | `stream start [--confirm-preflight]`, `stream stop`, `stream resync`, `record start`, `record stop` |
| Scenes & transitions | `scene list\|get\|create\|delete\|rename\|duplicate\|set`, `transition set [--kind cut\|fade\|fade_to_black] [--duration-ms N]` |
| Sources & canvas (horizontal + `--canvas vertical`) | `source list\|get\|add\|remove\|rename\|reorder`, `source transform` (`--x --y --w --h --opacity --visible --locked --preset fit\|fill\|center\|pip_br\|pip_bl\|pip_tr\|pip_tl`), `source crop`, `source effects` (`--mask --radius --border-width --border-rgb --shadow --remove-background --fast-cutout --reset`), `source props`, `source patch --patch-json '<json>'` |
| Audio, video & output | `audio get\|set`, `video set` (main + vertical canvas), `output set` |
| Destinations | `destinations list\|add\|set\|remove` (`--key-env <VAR>` or `--key-stdin` only) |
| OBS import | `import-obs [--profile P] [--scene-collection S] [--scene N] [--dry-run] [--no-secrets] [--json]` |

While streaming, `destinations add|set|remove` also start or stop that destination. The last live destination can't be disabled or removed (`last_live_destination`, exit `6`: use `stream stop`), and server, key, canvas or test mode can't change while it is live (`destination_live`, exit `6`).

`kastro --selftest [--list]` is a separate diagnostic for people: it prints plain text, not JSON.

## PowerShell Wrappers (`scripts/agent/`)

- `scripts/agent/status.ps1` — live or offline status JSON.
- `scripts/agent/canvas.ps1 <args...>` — universal wrapper for `schema`, `scene`, `source`, `transition`, `audio`, `video`, `output`, `destinations`.
- `scripts/agent/start-stream.ps1 [-ConfirmPreflight] [-WaitSeconds 30]` — starts stream and optionally waits until a destination reaches `live`. Prints a single JSON object: the start response, or the last `status` when it waits (exit `124` on timeout).
- `scripts/agent/stop-stream.ps1` — stops stream cleanly.
- `scripts/agent/logs.ps1 [-Lines 80]` — redacted log tail.
- `scripts/agent/configure-from-obs.ps1 [-Apply]` — OBS import (`--dry-run` by default).
