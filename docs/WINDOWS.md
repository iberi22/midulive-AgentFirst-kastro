# Kastro on Windows

This fork builds and publishes Windows binaries from GitHub Actions. Nothing
needs to be compiled on your machine.

## Requirements

- Windows 10 2004 (64-bit) or Windows 11.
- Microsoft Edge WebView2 runtime (preinstalled on Windows 11; the bootstrapper
  is included by the installer when needed).
- For hardware encoding: an NVIDIA (NVENC), AMD (AMF) or Intel (QSV) GPU with
  up-to-date drivers. Without one, Kastro falls back to the software
  Media Foundation encoder (CPU).
- HEVC recording/streaming needs a GPU HEVC encoder or the optional
  "HEVC Video Extensions" feature. Without HEVC, recording gracefully falls
  back to H.264 and logs a warning.

## Install

1. Download `Kastro-<version>-windows-x64.zip` from
   [Releases](https://github.com/iberi22/midulive-AgentFirst-kastro/releases).
2. Unzip it anywhere (e.g. `%LOCALAPPDATA%\Programs\Kastro`) and run
   `kastro.exe`.
3. Because this fork's binaries are not Authenticode-signed yet, Windows
   SmartScreen may warn on first launch: choose **More info → Run anyway**.

When `scripts/install-windows.ps1` (automated install, see [TODO.md](../TODO.md)
Phase 5) is available, it will install, add the folder to your user `PATH`,
and offer to import your OBS configuration automatically.

## Import your OBS configuration

Close OBS first (it rewrites its config on exit), then preview the import —
this writes nothing:

```powershell
kastro.exe import-obs --profile <obs-profile> --scene-collection "<collection>" --dry-run --report .\obs-report.json
```

The redacted JSON report lists the imported video/output, destinations (only
`key_present` and key length — never the keys), scenes/sources and notes about
anything that could not be imported. Remove `--dry-run` to apply it.

What is imported: canvas/video settings, encoder and bitrates, recording
folder and codec, the main RTMP service, Aitum Multistream outputs, microphone
and system audio, scenes in OBS order (groups are flattened), Windows sources
(`monitor_capture`, `dshow_input`, WASAPI, `text_gdiplus`, window/game capture
by title), the collection transition, and the vertical canvas when present.

Known limitations are always listed in the report notes (rotation/flips,
nested scenes on secondary canvases, browser page audio, window ids that must
be re-picked, cameras not currently connected).

## Troubleshooting

| Symptom | Likely cause / action |
|---|---|
| "No suitable transform was found" when starting a stream | No H.264 encoder MFT available. Update GPU drivers; on Windows 11 the software encoder ships with the OS. |
| Recording falls back to H.264 | No HEVC encoder on this machine (see Requirements). |
| A camera from OBS shows as missing | The device is not connected right now, or OBS used a DirectShow id that changed; re-pick the camera in Settings → Sources. |
| A window source is empty | Windows capture needs the window to exist (minimized windows are not captured); re-pick it. |
| SmartScreen warning | Unsigned build; see Install step 3. Signing is planned (Azure Trusted Signing). |
| The window never appears; the log only has the startup line, and running it from a terminal prints `Creating DirectX render pipelines: ... path ... (os error 3)` | You are running a **dev** (`cargo build` / `package-windows.ps1 -Dev`) binary. In debug builds the GPUI renderer loads `src/shaders.hlsl` from the build machine's source path, which does not exist on another PC. Use a release package (`scripts/package.ps1`, or the `Kastro-<version>-windows-x64.zip` build artifact). |

Logs are written to `%LOCALAPPDATA%\Kastro\Logs\kastro.log` (override with
`KASTRO_LOG_DIR` or legacy `MIDULIVE_LOG_DIR`). Never paste stream keys or
tokens when sharing logs or reports.
