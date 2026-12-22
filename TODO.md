# TODO — Midulive AgentFirst: Windows + OBS + Agentic 100%

> Proyecto: fork `iberi22/midulive-AgentFirst-kastro` de `midudev/midulive` (Rust, streaming multidestino).
> **Paradigma de este proyecto: cero builds de Cargo en esta máquina.** Todo compila/testea en GitHub Actions (`windows-latest` / `macos-latest`) y los artefactos se descargan con `gh run download`.
> Análisis previo: 6 subagentes Ember 1.1 en paralelo (puertos Windows, importador OBS, superficie agéntica, CI, upstream, tests). Este TODO los sintetiza.

## Estado de partida (verificado 2026-12-15)

- [x] Fork clonado en `C:\Users\belal\repos\midulive-AgentFirst` (`origin/main` = `36a3769`)
- [x] Upstream real: `midudev/midulive` — nuestro `main` va **62 commits detrás** (`upstream/main` = `577a8e7`)
- [x] App macOS-only por diseño: sin ffmpeg (RTMP/FLV/MP4 propios), captura ScreenCaptureKit, encode VideoToolbox, todo el `unsafe` en `crates/platform` sin `cfg(target_os)`; `build.rs` pasa flag Mach-O al linker → **no compila en Windows tal cual**
- [x] Importador OBS ya existe y está testeado (`src/obs_import.rs`, CLI `--import-obs [--dry-run] [--force]`, nunca imprime claves) pero es macOS-céntrico
- [x] Sin superficie agéntica: no hay `--help`/`--version`/CLI parser/MCP; un argumento desconocido abre la GUI
- [x] Único workflow: `release.yml` macOS arm64 (dispara solo con commit `chore(release):`)

## Estrategia de puerto Windows (decisión)

No reescribir el port. Existen dos ports completos de terceros (issue upstream #1):

- [ ] **Base: `ElegantCatterpillar/midulive@feat/windows`** (`fba2fa9`, 67 ficheros, +16.6k líneas): crate `platform-windows` completo (WGC, D3D11, MF NVENC/AMF/QSV, WASAPI, WebView2, ONNX), 72 commits atómicos, declara 312 tests OK en Win11/NVIDIA. **Sin CI propio** → la primera verificación real será nuestro pipeline.
- [ ] **Referencia: `jonathanmanchego/midulive@windows-port`** (`c2d4ad9`, base = nuestro HEAD): trae `ci.yml`, Inno Setup y `docs/WINDOWS.md`, pero en squash de 77 ficheros y su CI falló por el workflow.
- [ ] Descartado como vía principal: ffmpeg sidecar (la arquitectura codifica in-process: fan-out RTMP, recorder y Enhanced Broadcasting dependen de ello). ffmpeg solo como receptor RTMP de tests nocturnos.
- [ ] Legal/marca antes de distribuir builds (ver `NOTICE.md`/`TRADEMARKS.md`): nombre e icono propios, crédito «Based on Midulive by midudev», regenerar `THIRD_PARTY_LICENSES.md`, OAuth Twitch/YouTube propios (secretos de Actions, nunca en repo).

## Fase 0 — CI remota mínima (hoy, sin tocar Rust)

- [x] `.github/workflows/ci.yml`: job `windows (fmt)` en cada push a `agent/**` (rápido, sin compilar deps) + job `macos (regresión, tests)` solo en PR/`main`/dispatch manual; caché Swatinem; `paths-ignore` docs/web/md; concurrencia con cancelación en ramas
- [x] `scripts/package-windows.ps1` (dev/release → zip + sha256) listo para Fase 1
- [x] `.gitignore`: `service.json`, `*.pre-obs-*.json`, `obs-report.json` (nada de secretos versionados)
- [ ] Fijar default de `gh` al fork: `gh repo set-default iberi22/midulive-AgentFirst-kastro` (trampa conocida: `gh` sin `-R` resolvía al upstream)
- [ ] Secretos del fork (solo si se quiere login Twitch/YT en builds): `gh secret set MIDULIVE_TWITCH_CLIENT_ID -R iberi22/midulive-AgentFirst-kastro` (+ YouTube opcionales). **Jamás** stream keys en el repo ni en logs.
- [x] Aceptación: primer run verde de la rama `agent/windows-agentic` — run 49654420686 (windows fmt 22s, tras `fmt-fix` remoto `c31042b`)

## Fase 1 — Adoptar el port Windows y compilarlo en Actions

- [x] Rama `agent/windows-port` desde `elegant/feat/windows` (`fba2fa9`) + merge de `upstream/main` (`577a8e7`) el 2026-12-15: solo 5 conflictos (Cargo.lock, docs/GUIDE.md, src/main.rs, src/selftest.rs, src/ui/twitch.rs), resueltos conservando port + upstream; todo Windows tras `cfg(windows)`, macOS intacto
- [x] Habilitar en `ci.yml` el job Windows completo y renombrar el check a `windows (fmt+clippy+test+build)`: `cargo fmt --all --check` → `cargo clippy -p midulive --all-targets --locked` (**sin** `-D warnings` por ahora: el código upstream/portado no pasaba esa barrera — ~40 lints de estilo bajo el Clippy actual; barrido de lints pendiente, re-habilitar `-D warnings` al cerrarlo) → `cargo test -p midulive --locked` + `cargo test -p midulive-platform-windows --locked` → `cargo build -p midulive --locked` (perfil dev) → `package-windows.ps1 -Dev` → artefacto `midulive-windows-x64-<sha>` (retención 7 días). Nota: `-p midulive` y no `--workspace` porque el workspace contiene ambos crates de plataforma (macOS+Windows) y cada SO solo debe compilar el suyo. Dispatches con inputs `windows`/`macos`/`package` para correr un solo job
- [ ] `rust-toolchain.toml` fijando canal estable actual con `rustfmt`+`clippy` (edition 2024 ≥ 1.85)
- [x] Aceptación Windows: CI verde en `windows-2025` — run **49682775940** (30m41s: fmt+clippy+tests raíz 321 passed con 5 skips probe-visibles sin encoder HEVC/HW en runner + tests platform-windows + build + paquete + upload) y run 49687776666 (13m48s). Artefacto verificado: `Midulive-0.4.0-windows-x64.zip` (14.1 MB, `midulive.exe` 42.5 MB dev) descargado con `gh run download`
- [ ] Aceptación macOS: regresión configurada (`macos-15`, tests `-p midulive`) pero **bloqueada por infraestructura**: 3 dispatches (49687776666, 49690291086, 49692708314) cancelados en cola a los 15m sin runner asignado (0 pasos ejecutados). Reintentar cuando el pool macOS responda; no es fallo de código observado
- [ ] Riesgos abiertos a vigilar en CI: tests GPUI headless en runner Windows, límite de sesiones NVENC consumer (multitrack), HEVC según extensiones del SO (fallback H.264 con aviso), SmartScreen por falta de firma (futuro: Azure Trusted Signing)

## Fase 2 — Importador OBS → Midulive en Windows

El parser actual es portable; hay que cerrarlo para OBS Windows. Orden:

- [x] Selección explícita: `--profile <nombre>`, `--scene-collection <nombre>`, `--scene <nombre>`, alias `import-obs`; layouts: vivo (`%APPDATA%\obs-studio\basic\...`), exportado (`swal-obs-config\profiles\<Name>\` + escenas sueltas), ruta directa a perfil/fichero; errores con nombres disponibles
- [x] Nuevos flags seguros: `--no-secrets` (destinos sin clave y deshabilitados), `--report <ruta.json>` redactado (`key_present`+longitud, nunca valores), `--out-config <ruta>` para pruebas; **nunca** flag `--key`
- [x] Ids de fuente Windows: `monitor_capture`→Display (uuid del monitor), `window_capture`/`game_capture` (parseo `window` por la derecha → título; campos app/class en `SourceKind::Window` pendientes — hoy se re-elige la ventana), `dshow_input`→Camera (device id completo, match por nombre), `wasapi_input_capture`→mic, `wasapi_output_capture`→audio sistema, `text_gdiplus`→Text
- [x] Encoders: `amd`/`h264_texture_amf`/`ffmpeg_nvenc`/`ffmpeg_vaapi_tex`→H264Hardware, AV1→nota+fallback; perfil numérico 100/77/66; fallback bitrate Advanced→Simple; leer `bwtest`; leer `recordEncoder.json`→`record_codec`
- [x] Grupos OBS: indexados de `groups[]` y **aplanados** componiendo transformaciones (pos/escala), con nota en el informe
- [x] Lienzo vertical Aitum/`vertical-canvas` → `Config.vertical` + destinos con `canvas=Vertical` cuando la salida se reconoce; importar transición de colección (Cut/Fade/FadeToBlack ES/EN, incl. «Desvanecimiento»). Pendiente fino: la salida «Vertical Stream» de Aitum puede quedar en Main si su nombre en el plugin difiere del de `aitum.json`
- [ ] Higiene de secretos: las secciones `[Twitch]/[YouTube]/[Auth]` con tokens OAuth de `basic.ini` ya se ignoran (el importador nunca las lee ni loguea); pendientes backup `.pre-obs-*` con permisos restringidos y ACL solo-propietario en Windows
- [x] Tests en `obs_import::tests` con instalaciones OBS temporales (fuentes Windows, grupos/filtro, encoders, no-secrets sin filtrar claves en stdout/reporte/notes) — CI Windows verde runs 49697320435 y 49699741899
- [x] Aceptación en esta máquina (binario de Actions, sin compilar aquí): `midulive import-obs --profile kick --scene-collection "SWAL Windows" --dry-run --report …` ejecutado el 2026-12-15 → 1920×1080@60, encoder «amd»→Media Foundation H.264 hardware 7100/128 kbps, vertical 1080×1920 habilitado, destinos Kick (clave presente, `/app` completado) y YouTube activos, 12 escenas (PRINCIPAL activa, 21 fuentes), grupo «Grupo» aplanado con nota, 47 notas informativas, **cero claves en salida/reporte**. Import real (sin `--dry-run`, con OBS cerrado) queda para la Fase 6
- [ ] Fase C (tras port de captura): enumeración Windows real con los mismos ids que usa OBS (`EnumDisplayMonitors`, Media Foundation/DirectShow) para que las fuentes importadas resuelvan sin re-elegir

## Fase 3 — Agentic 100%: solo CLI + scripts (SIN MCP), proveedor OpenCode Go

Objetivo: **instalar en este PC y que se auto-configure solo**. Los agentes de IA (modelos vía **OpenCode Go**) operan y configuran TODO el stream: emisión, grabación, escenas, **overlays, filtros y efectos**, sin tocar la GUI. Superficie única: **comandos CLI del binario (`--json`) + scripts** (PowerShell en Windows, sh en macOS). **No MCP, no HTTP.**

Principio: **un solo proceso dueño del Engine** (GUI abierta o modo daemon headless Lanzado por los scripts). Los comandos CLI que necesitan el motor en vivo hablan con ese proceso por IPC interno (named pipe en Windows / UDS en macOS); los comandos de edición de configuración operan sobre `config.json` a través del propio binario (`normalize()`+`save_seq`), nunca a mano.

- [ ] Contrato primero: `docs/AGENT.md` (comandos CLI v1, salida JSON única por stdout, errores tipados, redacción, exit codes 0/1/2/3/4/5/6/124) — sin código
- [ ] `src/agent/service.rs` (`AgentService`): envuelve `Engine`+`Config` sin GPUI ni prompts; `preflight` reutiliza `preflight_problems`; confirmaciones de UI → flags (`confirm_preflight`) o errores tipados; cada mutación pasa por `normalize()`+`save_seq`
- [ ] Transporte interno CLI↔dueño: named pipe/UDS + fichero `agent.lock` con PID (single-owner; el daemon nunca auto-emite; si la GUI corre, la CLI habla con ella en vez de crear otro motor)
- [ ] `status.json` espejo redactado (≤1 escritura/s, 0600): streaming/recording, escena activa, destinos con estado/kbps, rutas — **nunca** claves ni tokens (solo `key_configured: bool`); también frotar `server+key` de cualquier mensaje de error
- [ ] CLI agéntica `--json` (parseo manual estilo casa, sin clap): `--help`/`--version` reales (early-exit antes de GUI),
  - control: `status`, `daemon start|stop|status`, `stream start|stop|resync [--wait]`, `record start|stop`, `snapshot`, `logs tail`
  - escenas/fuentes/overlays: `scene list|create|delete|rename|set`, `source list|add|remove|update` (display/window/camera/image/text/browser/video/color), `source geometry|visible|crop`, overlays = fuentes text/image/browser/countdown editables por CLI
  - filtros/efectos: `source effects set` (máscara redondeada/circular, borde, sombra, quitar fondo on/off, opacidad, volumen/ganancia), `transition set`
  - destinos/audio/salida: `destinations list|add|remove|enable|disable` (claves solo por stdin/env, jamás por argumento ni log), `audio set` (mic/sistema mute/volumen/device), `video set`, `output set` (encoder/bitrates/record), `devices list`
  - `import-obs --json` (Fase 2). Idempotencia: repetir `stream start` ya emitiendo → `ok, changed:false`
- [ ] Scripts para agentes: `scripts/agent/*.ps1` (Windows) y `scripts/agent/*.sh` (macOS) — wrappers finos sobre la CLI que devuelven JSON y propagan exit codes: `status`, `start-stream`, `stop-stream`, `snapshot`, `logs`, `import-obs`, `configure-from-obs` (detecta `%APPDATA%\obs-studio`, dry-run con reporte, aplica solo con `-Apply`)
- [ ] **Proveedor OpenCode Go**: `agents/opencode-go/` con `opencode.json` de ejemplo (modelo ejecutor `opencode-go/muse-ember-1.1-free`; modelo planificador configurable — elegir en el picker de OpenCode los IDs vigentes de Go), `AGENTS.md` con el workflow del agente (status→preflight→start→esperar Live→verificar stats→logs si falla; nunca pedir/mostrar claves; no editar `config.json` a mano) y la instrucción de usar solo `scripts/agent/*` + CLI `--json`
- [ ] Artefactos: `AGENTS.md` (trabajar en el repo), `docs/AGENT.md` (contrato CLI completo + ejemplos PowerShell)
- [ ] Fuera de v1 (explícito): MCP/HTTP (descartados por decisión del proyecto), cambiar título/categoría en vivo (Twitch `update_channel` en fase 2), chat, bitrate/resolución en vivo (`needs_restart`)
- [ ] Aceptación: smoke L1 con el binario de Actions — `scripts/agent/status.ps1` devuelve JSON válido; `import-obs --dry-run` desde el script de instalación no escribe config; editar un overlay de texto y un efecto por CLI se refleja en `config show` (redactado); ninguna clave en stdout/stderr/reports

## Fase 4 — Tests del pipeline rápido (niveles L0–L5)

- [ ] **L0 unitarios puros** (PR, bloqueante): config, mapeo OBS (tabla por `id` de fuente incl. variante Windows), FLV/AMF, RTMP, governor/retry — sin GPU/cámara/red real
- [ ] **L1 smoke CLI** (PR, bloqueante): `tests/cli_smoke.rs` con `CARGO_BIN_EXE_midulive`, config dir en tempdir, timeouts duros — `--help`, flag desconocido (exit 2 sin GUI), import dry-run sin escribir, `--selftest --dry-run`, CLI `--json` (status/escenas/efectos)
- [ ] **L2 pipeline falso** (PR, bloqueante): `fake_server()` RTMP local promovido a test-support + `FakeEncoder`/`FrameSource` sintéticos; sesión 3s 320×180 verificando keyframes, timestamps y MP4 parseable sin ffprobe
- [ ] **L3 encode real corto** (probe en CI): encoder software de MF/VT; si no hay encoder → skip **visible** con `encoder-probe.json` como artefacto, nunca verde vacío
- [ ] **L4 nocturno** (`schedule`/`workflow_dispatch`): ffmpeg externo (generado en CI, no commiteado) `testsrc`+sine → ffprobe (duración, fps, audio no mudo); egress RTMP contra listener ffmpeg; SRT/RTMP-ingest siguen `#[ignore]` hasta que exista la fuente
- [ ] **L5 manual en esta máquina** (`docs/qa/manual-windows.md`): checklist firmada — captura real (multi-monitor/DPI/oclusión), cámara, WASAPI loopback, NVENC 1080p60, paridad OBS (importar colección desechable y comparar ±2px), soak 50 ciclos; evidencia redactada (comandos, logs sin claves, ffprobe, PNGs)
- [ ] Paso de escaneo de secretos en CI (gitleaks o grep de formatos + allowlist `FAKE`)

## Fase 5 — Empaquetado y release Windows

- [x] **Branding propio del fork (TRADEMARKS/NOTICE)**: nombre **Kastro** (`kastro.exe` / `Kastro.app`), bundle ID `io.github.iberi22.kastro`, icono SVG original (`resources/icon.svg` → `AppIcon.ico`, `AppIcon.icns`, `docs/icon.png` vía `scripts/make-icon.py`), crédito legal «Based on Midulive by midudev» en About, migración por copia de `Midulive/config.json` → `Kastro/config.json` sin borrar la carpeta vieja, documentación OAuth en `docs/DEVELOPMENT.md`.
- [ ] `scripts/package-windows.ps1` en modo release (zip `Kastro-<versión>-windows-x64.zip` + `.sha256`; solo `kastro.exe` + licencias — sin ffmpeg sidecar)
- [ ] Decisión instalador: portable zip + `install.ps1` por usuario (patrón Elegant, con rollback) vs Inno Setup `setup.exe` (patrón jonathan); incluir bootstrapper WebView2 Evergreen; manifiesto DPI `PerMonitorV2` + icono `.ico`
- [ ] **`scripts/install-windows.ps1` (instalación agéntica)**: instala en `%LOCALAPPDATA%\Programs\Midulive`, añade al PATH de usuario, detecta OBS en `%APPDATA%\obs-studio`, ejecuta `configure-from-obs` (dry-run con reporte redactado y `-Apply` para importar de verdad), deja copia de `agents/opencode-go/` (config OpenCode Go lista para tus agentes) y verifica con `status --json`
- [ ] `release.yml` a 3 jobs: `release-macos` + `release-windows` (solo suben artefactos) → `publish` (único con `contents: write`, crea la release una vez); mantener disparo `chore(release):`
- [ ] Firma: sin certificado → SmartScreen la primera vez (documentarlo); dejar hook listo para Azure Trusted Signing
- [ ] Web pública: selector por plataforma en `web/main.js` (hoy busca solo `-macos-arm64.zip`)

## Fase 6 — Validación final en esta máquina (sin compilar local)

- [ ] Descargar artefacto Windows desde Actions (`gh run download`) y descomprimir en carpeta de pruebas
- [ ] `--help`, `--version`, `status --json` (vía `scripts/agent/status.ps1`) con `MIDULIVE_CONFIG_DIR`/`MIDULIVE_LOG_DIR` desechables
- [ ] Import OBS real con `--profile kick --scene-collection "SWAL Windows"` (primero `--dry-run`, comparar contra OBS, luego importar en serio con OBS cerrado)
- [ ] Sesión real: pantalla + cámara + mic + audio sistema → RTMP local (ffmpeg listener) y/o Twitch en modo test; grabación MP4; snapshot PNG; desconectar cámara en vivo; parar con `stream stop`
- [ ] Comentar el avance en el issue upstream [#1](https://github.com/midudev/midulive/issues/1) y ofrecerse a mantener Windows (el repo no acepta PRs externos sin ser colaborador)

## Loop diario remoto (PowerShell, cero Cargo local)

```powershell
cd C:\Users\belal\repos\midulive-AgentFirst
git switch -c agent/<tema-corto>          # ramas agent/*, nunca directo a main
# ...editar código (sin cargo local)...
git add -A; git commit -m "feat(ci): mensaje"
git push -u origin agent/<tema-corto>     # el push ya dispara ci.yml
$run = gh run list -R iberi22/midulive-AgentFirst-kastro --workflow ci.yml --branch agent/<tema-corto> --limit 1 --json databaseId --jq '.[0].databaseId'
gh run watch $run -R iberi22/midulive-AgentFirst-kastro --exit-status --interval 10
gh run view $run -R iberi22/midulive-AgentFirst-kastro --log-failed   # si falla
gh run download $run -R iberi22/midulive-AgentFirst-kastro --pattern 'midulive-windows-*' -D dist\download
gh pr create -R iberi22/midulive-AgentFirst-kastro --base main --head agent/<tema-corto> --title "..." --body "..."
gh pr checks --watch -R iberi22/midulive-AgentFirst-kastro
gh pr merge <rama> -R iberi22/midulive-AgentFirst-kastro --squash --delete-branch
```

## Riesgos conocidos

- Las afirmaciones de los ports de terceros (tests verdes, Twitch real) **no están verificadas** hasta que el job Windows de Fase 1 pase en `windows-2025`.
- 62 commits de upstream por delante: el rebase del port traerá conflictos en UI/engine; mantener macOS verde en cada fase es la red de seguridad.
- Panel GPUI-Windows no vendorizado (`gpui-pre-windows` viene de crates.io): preview sin zero-copy en v1 (copia CPU por frame) o parche a `vendor/gpui-pre` si hace falta `paint_surface`.
- YAML para branch protection: checks `windows (fmt+clippy+test+build)` y `macos (regresión, tests)`; `scripts/release.sh` pushea a `main` y habrá que adaptarlo (tag + PR mergeado) cuando la protección esté activa.
