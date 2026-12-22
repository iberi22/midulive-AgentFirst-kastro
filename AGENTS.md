# AGENTS.md — Kastro (Midulive AgentFirst)

Proyecto independiente en Rust (`iberi22/midulive-AgentFirst-kastro`), basado originalmente en `midudev/midulive` (GPL-3.0-only, atribución en `NOTICE.md`). Objetivo: usable en Windows en este PC, auto-configurado desde OBS Studio, operable 100% por agentes de IA. Plan completo por fases: [`TODO.md`](TODO.md).

## Reglas del proyecto (no negociables)

- **Cero Cargo en esta máquina.** Todo build/test/clippy/fmt corre en GitHub Actions; los artefactos se bajan con `gh run download`. Loop: push a `agent/*` → `gh run watch` → bajar artefacto. (El formateo también es remoto y rápido en Ubuntu: `gh workflow run fmt-fix.yml -f branch=<rama>`.)
- **Sin MCP.** La superficie agéntica es únicamente CLI del binario con `--json` + scripts en `scripts/agent/` (PowerShell en Windows, sh en macOS). Proveedor de modelos: OpenCode Go — ver [`agents/opencode-go/`](agents/opencode-go/README.md).
- **Jamás secretos en texto:** nada de stream keys, tokens OAuth ni `service.json` en repo, logs, reports o respuestas de agente. Los informes van redactados (`key_present` + longitud). Claves solo por stdin/env. La CI ejecuta un escaneo de secretos en `lint-and-secrets`.
- `config.json` no se edita a mano: todo cambio pasa por comandos del binario (`normalize()` + `save_seq`).
- Todo el `unsafe` vive en `crates/platform` (macOS) y `crates/platform-windows` (Windows). `src/` declara `#![forbid(unsafe_code)]`: respétalo.
- Una sola instancia de Kastro por máquina (lockfile del dueño). Nunca dos motores.
- **Mantenimiento independiente (sin auto-merge con upstream):** ramas `agent/<tema>` contra `origin` (`iberi22/midulive-AgentFirst-kastro`). Todos los `gh` usan `-R iberi22/midulive-AgentFirst-kastro`. El workflow `upstream-radar.yml` revisa semanalmente `midudev/midulive` en modo solo lectura; si algún fix portable aporta valor, se porta con `git cherry-pick` en una rama `agent/cherry-pick-<tema>`.
- Base Windows: `crates/platform-windows` + Windows verde en `main`/PR. macOS no es prioritario: su job `macos (regresión, tests)` solo corre a mano (`gh workflow run ci.yml -f macos=true`) y no bloquea merges.

## Workflows de GitHub Actions

- `ci.yml`: pre-check rápido en Ubuntu (`fmt + secrets`) → `windows (clippy+test+build)` (empaqueta artefacto release `kastro-windows-x64-<sha>`) en PR/`main`/dispatch; `macos (regresión, tests)` solo por dispatch con `macos=true`.
- `ci-failure-issue.yml`: mantiene **un único issue** (`ci-main`) si falla `main` y lo cierra automáticamente al volver a verde. No abre issues para ramas WIP `agent/*`.
- `fmt-fix.yml`: aplica `cargo fmt --all` en `ubuntu-latest` y pushea a la rama indicada.
- `upstream-radar.yml`: seguimiento semanal de solo lectura de `midudev/midulive` en un único issue (`upstream-radar`).
- `release.yml`: publicación macOS + Windows por tag `vX.Y.Z` o `workflow_dispatch`.

## Mapa rápido

- `src/main.rs` — entry: dispatch CLI (import-obs/selftest/agente) antes de la GUI.
- `src/config.rs` — `Config` (escenas, fuentes, destinos, efectos).
- `src/obs_import.rs` — importador OBS→Kastro (perfiles, escenas, Aitum, destinos).
- `src/engine/` — motor RTMP/FLV/recorder/audio (portable) + compositor/devices.
- `src/agent/` — `AgentService` + IPC + protocolo CLI (Fase 3).
- `crates/platform` / `crates/platform-windows` — FFI macOS / Windows.
- `scripts/` — bundle/package (macOS), `package-windows.ps1`, `install.ps1`, `agent/*` (operación por agentes).
- `docs/AGENT.md` — contrato CLI para agentes (Fase 3).
