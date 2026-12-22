//! Servicio de ejecución agéntica: aplica mutaciones sobre `Config` y el
//! `Engine` vivo (si está disponible) con validación, normalización y redacción.

use super::{
    AgentOutcome, AgentResponse, EXIT_ERR, EXIT_NOT_FOUND, EXIT_OWNER, EXIT_PREFLIGHT, EXIT_STREAM,
    EXIT_USAGE, SyncMask, redact_secrets, redacted_config, schema_json,
};
use crate::config::{
    BrowserSource, Canvas, ChatFeed, ChatOverlayStyle, Config, Countdown, Crop, Destination,
    Effects, Layout, Mask, Platform, Scene, Source, SourceKind, TransitionKind, TwitchAlertStyle,
    new_id, now_ms,
};
use crate::engine::{DestState, Engine, devices};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CanvasArg {
    Main,
    Vertical,
}

impl From<CanvasArg> for Canvas {
    fn from(value: CanvasArg) -> Self {
        match value {
            CanvasArg::Main => Canvas::Main,
            CanvasArg::Vertical => Canvas::Vertical,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayoutPreset {
    Fit,
    Fill,
    Center,
    PipBr,
    PipBl,
    PipTr,
    PipTl,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CountdownAction {
    Start,
    Pause,
    Reset,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum AgentRequest {
    Status,
    Schema,
    Preflight,
    ConfigShow,
    DevicesList,
    LogsTail {
        lines: usize,
    },
    StreamStart {
        confirm_preflight: bool,
    },
    StreamStop,
    StreamResync,
    RecordStart,
    RecordStop,
    SceneList,
    SceneGet {
        scene: String,
    },
    SceneCreate {
        name: String,
        activate: bool,
    },
    SceneDelete {
        scene: String,
    },
    SceneRename {
        scene: String,
        name: String,
    },
    SceneDuplicate {
        scene: String,
        name: Option<String>,
        activate: bool,
    },
    SceneSet {
        scene: String,
    },
    TransitionSet {
        kind: Option<TransitionKind>,
        duration_ms: Option<u32>,
    },
    SourceList {
        scene: Option<String>,
    },
    SourceGet {
        scene: Option<String>,
        source: String,
    },
    SourceAdd {
        scene: Option<String>,
        name: Option<String>,
        kind: String,
        #[serde(default)]
        params: Value,
    },
    SourceRemove {
        scene: Option<String>,
        source: String,
    },
    SourceRename {
        scene: Option<String>,
        source: String,
        name: String,
    },
    SourceReorder {
        scene: Option<String>,
        source: String,
        index: Option<usize>,
        to_front: bool,
        to_back: bool,
        onto: Option<String>,
    },
    SourceTransform {
        scene: Option<String>,
        source: String,
        canvas: CanvasArg,
        x: Option<f32>,
        y: Option<f32>,
        w: Option<f32>,
        h: Option<f32>,
        opacity: Option<f32>,
        visible: Option<bool>,
        locked: Option<bool>,
        preset: Option<LayoutPreset>,
    },
    SourceCrop {
        scene: Option<String>,
        source: String,
        canvas: CanvasArg,
        left: Option<f32>,
        top: Option<f32>,
        right: Option<f32>,
        bottom: Option<f32>,
        reset: bool,
    },
    SourceEffects {
        scene: Option<String>,
        source: String,
        mask: Option<Mask>,
        radius: Option<f32>,
        border_width: Option<f32>,
        border_rgb: Option<u32>,
        shadow: Option<bool>,
        remove_background: Option<bool>,
        fast_cutout: Option<bool>,
        reset: bool,
    },
    SourceProps {
        scene: Option<String>,
        source: String,
        #[serde(default)]
        params: Value,
    },
    SourcePatch {
        scene: Option<String>,
        source: String,
        patch: Value,
    },
    AudioGet,
    AudioSet {
        mic_enabled: Option<bool>,
        /// `None`: no cambia. `Some(None)`: vuelve al predeterminado (`null` en el IPC).
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "null_is_some_none"
        )]
        mic_device: Option<Option<String>>,
        mic_volume: Option<f32>,
        mic_muted: Option<bool>,
        voice_processing: Option<bool>,
        system_enabled: Option<bool>,
        system_volume: Option<f32>,
        system_muted: Option<bool>,
    },
    VideoSet {
        width: Option<u32>,
        height: Option<u32>,
        fps: Option<u32>,
        eco_preview: Option<bool>,
        vertical_enabled: Option<bool>,
        vertical_width: Option<u32>,
        vertical_height: Option<u32>,
        vertical_bitrate_kbps: Option<u32>,
    },
    OutputSet {
        video_bitrate_kbps: Option<u32>,
        audio_bitrate_kbps: Option<u32>,
        keyframe_interval_sec: Option<u32>,
        record_dir: Option<String>,
        auto_reconnect: Option<bool>,
        dynamic_bitrate: Option<bool>,
    },
    DestinationsList,
    DestinationAdd {
        platform: Platform,
        name: Option<String>,
        server: Option<String>,
        canvas: Option<CanvasArg>,
        enabled: Option<bool>,
        key: Option<String>,
    },
    DestinationSet {
        dest: String,
        enabled: Option<bool>,
        name: Option<String>,
        server: Option<String>,
        canvas: Option<CanvasArg>,
        bandwidth_test: Option<bool>,
        key: Option<String>,
    },
    DestinationRemove {
        dest: String,
    },
}

/// Serde lee `null` como el `None` de fuera: aquí un campo presente es siempre `Some`.
fn null_is_some_none<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(d).map(Some)
}

/// Comprobaciones previas al directo reutilizables con o sin GUI.
pub fn preflight_checks(config: &Config) -> Vec<String> {
    let mut problems = Vec::new();
    let enabled: Vec<&Destination> = config.destinations.iter().filter(|d| d.enabled).collect();
    if enabled.is_empty() {
        problems.push("No hay ningún destino de emisión habilitado.".into());
    }
    for d in &enabled {
        if d.server.trim().is_empty() {
            problems.push(format!("El destino '{}' no tiene servidor RTMP.", d.name));
        }
        if d.key.trim().is_empty() {
            problems.push(format!(
                "El destino '{}' no tiene clave de transmisión configurada.",
                d.name
            ));
        }
        if d.canvas == Canvas::Vertical && !config.vertical.enabled {
            problems.push(format!(
                "El destino '{}' usa lienzo vertical pero el lienzo vertical está desactivado.",
                d.name
            ));
        }
    }
    let scene = config.active_scene();
    if !scene.sources.iter().any(|s| s.visible) {
        problems.push(format!(
            "La escena activa '{}' no tiene ninguna fuente visible.",
            scene.name
        ));
    }
    if config.audio.mic_enabled && config.audio.mic_muted && !config.audio.system_enabled {
        problems
            .push("El micrófono está silenciado y el audio del sistema está desactivado.".into());
    }
    problems
}

fn find_scene_index(config: &Config, selector: Option<&str>) -> Result<usize, AgentResponse> {
    match selector {
        None => config
            .scenes
            .iter()
            .position(|s| s.id == config.active_scene)
            .ok_or_else(|| {
                AgentResponse::err(
                    EXIT_NOT_FOUND,
                    "scene_not_found",
                    "Escena activa no encontrada.",
                    None,
                )
            }),
        Some(sel) => {
            if let Ok(id) = sel.parse::<u64>()
                && let Some(idx) = config.scenes.iter().position(|s| s.id == id)
            {
                return Ok(idx);
            }
            config
                .scenes
                .iter()
                .position(|s| s.name.eq_ignore_ascii_case(sel))
                .ok_or_else(|| {
                    AgentResponse::err(
                        EXIT_NOT_FOUND,
                        "scene_not_found",
                        format!("No existe la escena '{sel}'."),
                        None,
                    )
                })
        }
    }
}

fn find_source_index(scene: &Scene, selector: &str) -> Result<usize, AgentResponse> {
    if let Ok(id) = selector.parse::<u64>()
        && let Some(idx) = scene.sources.iter().position(|s| s.id == id)
    {
        return Ok(idx);
    }
    scene
        .sources
        .iter()
        .position(|s| s.name.eq_ignore_ascii_case(selector))
        .ok_or_else(|| {
            AgentResponse::err(
                EXIT_NOT_FOUND,
                "source_not_found",
                format!(
                    "No existe la fuente '{selector}' en la escena '{}'.",
                    scene.name
                ),
                None,
            )
        })
}

fn find_dest_index(config: &Config, selector: &str) -> Result<usize, AgentResponse> {
    if let Ok(id) = selector.parse::<u64>()
        && let Some(idx) = config.destinations.iter().position(|d| d.id == id)
    {
        return Ok(idx);
    }
    config
        .destinations
        .iter()
        .position(|d| d.name.eq_ignore_ascii_case(selector))
        .ok_or_else(|| {
            AgentResponse::err(
                EXIT_NOT_FOUND,
                "destination_not_found",
                format!("No existe el destino '{selector}'."),
                None,
            )
        })
}

fn ok_outcome(changed: bool, data: Value, banner: Option<String>, sync: SyncMask) -> AgentOutcome {
    AgentOutcome {
        response: AgentResponse::ok(changed, data),
        banner,
        sync,
    }
}

fn err_outcome(resp: AgentResponse) -> AgentOutcome {
    AgentOutcome {
        response: resp,
        banner: None,
        sync: SyncMask::default(),
    }
}

fn dest_state_label(config: &Config, state: Option<&DestState>) -> Value {
    match state {
        None => Value::String("idle".into()),
        Some(DestState::Connecting) => Value::String("connecting".into()),
        Some(DestState::Live) => Value::String("live".into()),
        Some(DestState::Reconnecting { attempt, .. }) => json!({
            "state": "reconnecting",
            "attempt": attempt,
        }),
        Some(DestState::Failed(msg)) => json!({
            "state": "failed",
            "error": redact_secrets(config, msg),
        }),
        Some(DestState::Stopped) => Value::String("stopped".into()),
    }
}

/// Fuente tal como ha quedado guardada (ya normalizada).
fn stored_source(config: &Config, scene: usize, id: u64) -> Option<&Source> {
    config
        .scenes
        .get(scene)?
        .sources
        .iter()
        .find(|s| s.id == id)
}

fn stored_source_json(config: &Config, scene: usize, id: u64) -> Value {
    stored_source(config, scene, id)
        .and_then(|s| serde_json::to_value(s).ok())
        .unwrap_or(Value::Null)
}

/// Motor en directo e ids de los destinos a los que está emitiendo.
fn broadcasting(engine: Option<&Engine>) -> Option<(&Engine, Vec<u64>)> {
    let engine = engine.filter(|e| e.is_streaming())?;
    let sending = engine.stats().dests.iter().map(|d| d.id).collect();
    Some((engine, sending))
}

/// Quitar el único destino en directo dejaría la emisión sin salida: se exige `stream stop`.
fn last_live_destination(name: &str) -> AgentOutcome {
    err_outcome(AgentResponse::err(
        EXIT_STREAM,
        "last_live_destination",
        format!("'{name}' es el único destino en directo. Usa `kastro stream stop`."),
        None,
    ))
}

fn destination_start_failed(config: &Config, error: &anyhow::Error) -> AgentOutcome {
    err_outcome(AgentResponse::err(
        EXIT_STREAM,
        "destination_start_failed",
        redact_secrets(config, &format!("{error:#}")),
        None,
    ))
}

fn parse_hex_rgb(val: &Value) -> Option<u32> {
    if let Some(n) = val.as_u64() {
        return Some((n as u32) & 0x00FF_FFFF);
    }
    let s = val.as_str()?.trim().trim_start_matches('#');
    u32::from_str_radix(s, 16).ok().map(|n| n & 0x00FF_FFFF)
}

fn build_source_kind(kind: &str, params: &Value) -> Result<SourceKind, AgentResponse> {
    let str_opt = |k: &str| params.get(k).and_then(Value::as_str).map(String::from);
    let u32_opt = |k: &str| params.get(k).and_then(Value::as_u64).map(|v| v as u32);
    let u64_opt = |k: &str| params.get(k).and_then(Value::as_u64);
    let f32_opt = |k: &str| params.get(k).and_then(Value::as_f64).map(|v| v as f32);
    let bool_opt = |k: &str| params.get(k).and_then(Value::as_bool);

    match kind.to_ascii_lowercase().as_str() {
        "display" => Ok(SourceKind::Display {
            display_id: u32_opt("display_id").unwrap_or(0),
            show_cursor: bool_opt("show_cursor").unwrap_or(true),
            uuid: str_opt("uuid"),
        }),
        "window" => Ok(SourceKind::Window {
            window_id: u32_opt("window_id").unwrap_or(0),
            title: str_opt("title").unwrap_or_default(),
        }),
        "camera" => Ok(SourceKind::Camera {
            device_id: str_opt("device_id").unwrap_or_default(),
        }),
        "image" => Ok(SourceKind::Image {
            path: str_opt("path").unwrap_or_default(),
        }),
        "video" => Ok(SourceKind::Video {
            path: str_opt("path").unwrap_or_default(),
            looping: bool_opt("looping").unwrap_or(true),
            muted: bool_opt("muted").unwrap_or(false),
        }),
        "color" => Ok(SourceKind::Color {
            rgb: params
                .get("rgb")
                .and_then(parse_hex_rgb)
                .unwrap_or(0x1E1E2E),
        }),
        "text" => Ok(SourceKind::Text {
            text: str_opt("text").unwrap_or_else(|| "Kastro".into()),
            size: f32_opt("size").unwrap_or(48.0).clamp(8.0, 400.0),
            rgb: params
                .get("rgb")
                .and_then(parse_hex_rgb)
                .unwrap_or(0xFFFFFF),
        }),
        "countdown" => {
            let mut c = Countdown::default();
            if let Some(secs) = u64_opt("duration_secs") {
                c.duration_secs = secs.clamp(1, crate::config::COUNTDOWN_MAX_SECS);
            }
            if let Some(v) = bool_opt("auto_start") {
                c.auto_start = v;
            }
            if let Some(v) = bool_opt("auto_reset") {
                c.auto_reset = v;
            }
            Ok(SourceKind::Countdown(c))
        }
        "browser" => {
            let mut b = BrowserSource::default();
            if let Some(url) = str_opt("url") {
                b.url = url;
            }
            if let Some(w) = u32_opt("width").or_else(|| u32_opt("browser_width")) {
                b.width = w.clamp(64, 7680);
            }
            if let Some(h) = u32_opt("height").or_else(|| u32_opt("browser_height")) {
                b.height = h.clamp(64, 4320);
            }
            if let Some(fps) = u32_opt("fps") {
                b.fps = fps.clamp(1, 60);
            }
            if let Some(v) = bool_opt("adaptive_fps") {
                b.adaptive_fps = v;
            }
            if let Some(css) = str_opt("css") {
                b.css = css;
            }
            Ok(SourceKind::Browser(b))
        }
        "chat" => Ok(SourceKind::Chat(ChatOverlayStyle::default())),
        "chat_feed" => Ok(SourceKind::ChatFeed(ChatFeed::default())),
        "twitch_alerts" => Ok(SourceKind::TwitchAlerts(TwitchAlertStyle::default())),
        other => Err(AgentResponse::err(
            EXIT_USAGE,
            "invalid_source_kind",
            format!(
                "Tipo de fuente desconocido '{other}'. Usa: display, window, camera, image, video, color, text, countdown, browser, chat, chat_feed, twitch_alerts."
            ),
            None,
        )),
    }
}

fn apply_preset(
    preset: LayoutPreset,
    cw: f32,
    ch: f32,
    cur_w: f32,
    cur_h: f32,
) -> (f32, f32, f32, f32) {
    let margin = (cw.min(ch) * 0.03).round().max(16.0);
    let pip_w = (cw * 0.26).round().max(160.0);
    let pip_h = (pip_w * 9.0 / 16.0).round().max(90.0);
    match preset {
        LayoutPreset::Fit | LayoutPreset::Fill => (0.0, 0.0, cw, ch),
        LayoutPreset::Center => {
            let w = cur_w.max(32.0);
            let h = cur_h.max(32.0);
            (((cw - w) / 2.0).round(), ((ch - h) / 2.0).round(), w, h)
        }
        LayoutPreset::PipBr => (cw - pip_w - margin, ch - pip_h - margin, pip_w, pip_h),
        LayoutPreset::PipBl => (margin, ch - pip_h - margin, pip_w, pip_h),
        LayoutPreset::PipTr => (cw - pip_w - margin, margin, pip_w, pip_h),
        LayoutPreset::PipTl => (margin, margin, pip_w, pip_h),
    }
}

fn deep_merge_json(target: &mut Value, patch: &Value) {
    match (target, patch) {
        (Value::Object(t_map), Value::Object(p_map)) => {
            for (k, v) in p_map {
                deep_merge_json(t_map.entry(k.clone()).or_insert(Value::Null), v);
            }
        }
        (slot, v) => {
            *slot = v.clone();
        }
    }
}

/// Ejecuta cualquier `AgentRequest` sobre `config` y, si existe, el `Engine` vivo.
pub fn execute(config: &mut Config, engine: Option<&Engine>, req: &AgentRequest) -> AgentOutcome {
    match req {
        AgentRequest::Schema => ok_outcome(false, schema_json(), None, SyncMask::default()),
        AgentRequest::ConfigShow => {
            ok_outcome(false, redacted_config(config), None, SyncMask::default())
        }
        AgentRequest::Preflight => {
            let problems = preflight_checks(config);
            ok_outcome(
                false,
                json!({
                    "ready": problems.is_empty(),
                    "problems": problems,
                }),
                None,
                SyncMask::default(),
            )
        }
        AgentRequest::Status => {
            let active = config.active_scene();
            let live_data = if let Some(eng) = engine {
                let s = eng.stats();
                let dests: Vec<Value> = s
                    .dests
                    .iter()
                    .map(|d| {
                        let name = config
                            .destinations
                            .iter()
                            .find(|c| c.id == d.id)
                            .map(|c| c.name.as_str())
                            .unwrap_or("");
                        json!({
                            "id": d.id,
                            "name": name,
                            "state": dest_state_label(config, d.state.as_ref()),
                            "dropped_frames": d.dropped_frames,
                            "total_frames": d.total_frames,
                        })
                    })
                    .collect();
                json!({
                    "mode": "live_gui",
                    "streaming": s.streaming,
                    "recording": s.recording,
                    "stream_secs": s.stream_secs,
                    "record_secs": s.record_secs,
                    "record_bytes": s.record_bytes,
                    "total_kbps": s.total_kbps,
                    "fps": s.render_fps,
                    "frames_failed": s.frames_failed,
                    "frames_lagged": s.frames_lagged,
                    "destinations": dests,
                })
            } else {
                json!({
                    "mode": "offline_config",
                    "streaming": false,
                    "recording": false,
                })
            };
            ok_outcome(
                false,
                json!({
                    "version": env!("CARGO_PKG_VERSION"),
                    "pid": std::process::id(),
                    "config_path": Config::path().to_string_lossy(),
                    "active_scene": {
                        "id": active.id,
                        "name": active.name,
                        "source_count": active.sources.len(),
                    },
                    "canvas": {
                        "main": [config.video.width, config.video.height, config.video.fps],
                        "vertical_enabled": config.vertical.enabled,
                        "vertical": [config.vertical.width, config.vertical.height],
                    },
                    "engine": live_data,
                }),
                None,
                SyncMask::default(),
            )
        }
        AgentRequest::DevicesList => {
            let shareable = devices::list_shareable();
            let cameras = devices::list_cameras();
            let microphones = devices::list_microphones();
            ok_outcome(
                false,
                json!({
                    "displays": shareable.displays.iter().map(|d| json!({
                        "id": d.id, "uuid": d.uuid, "width": d.width, "height": d.height
                    })).collect::<Vec<_>>(),
                    "windows": shareable.windows.iter().map(|w| json!({
                        "id": w.id, "title": w.title, "app": w.app, "width": w.width, "height": w.height
                    })).collect::<Vec<_>>(),
                    "cameras": cameras.iter().map(|c| json!({
                        "id": c.id, "name": c.name
                    })).collect::<Vec<_>>(),
                    "microphones": microphones.iter().map(|m| json!({
                        "id": m.id, "name": m.name
                    })).collect::<Vec<_>>(),
                }),
                None,
                SyncMask::default(),
            )
        }
        AgentRequest::LogsTail { lines } => {
            let n = (*lines).clamp(1, 500);
            let Some(path) = crate::logging::path() else {
                return err_outcome(AgentResponse::err(
                    EXIT_NOT_FOUND,
                    "log_unavailable",
                    "No hay archivo de log configurado.",
                    None,
                ));
            };
            match std::fs::read_to_string(path) {
                Ok(content) => {
                    let all: Vec<&str> = content.lines().collect();
                    let start = all.len().saturating_sub(n);
                    let tail: Vec<String> = all[start..]
                        .iter()
                        .map(|l| redact_secrets(config, l))
                        .collect();
                    ok_outcome(
                        false,
                        json!({
                            "path": path.to_string_lossy(),
                            "lines": tail,
                        }),
                        None,
                        SyncMask::default(),
                    )
                }
                Err(e) => err_outcome(AgentResponse::err(
                    EXIT_ERR,
                    "log_read_error",
                    format!("No se pudo leer el log: {e}"),
                    None,
                )),
            }
        }
        AgentRequest::StreamStart { confirm_preflight } => {
            let Some(eng) = engine else {
                return err_outcome(AgentResponse::err(
                    EXIT_OWNER,
                    "owner_not_running",
                    "Kastro no está abierto. Abre la aplicación antes de controlar la transmisión en vivo.",
                    None,
                ));
            };
            if eng.is_streaming() {
                return ok_outcome(
                    false,
                    json!({ "streaming": true }),
                    None,
                    SyncMask::default(),
                );
            }
            let problems = preflight_checks(config);
            if !problems.is_empty() && !confirm_preflight {
                return err_outcome(AgentResponse::err(
                    EXIT_PREFLIGHT,
                    "preflight_required",
                    "Preflight encontró problemas. Resuélvelos o reintenta con --confirm-preflight.",
                    Some(json!({ "problems": problems })),
                ));
            }
            match eng.start_stream(config) {
                Ok(()) => ok_outcome(
                    true,
                    json!({ "streaming": true }),
                    Some("Agente: transmisión iniciada".into()),
                    SyncMask {
                        stream_state: true,
                        ..Default::default()
                    },
                ),
                Err(e) => err_outcome(AgentResponse::err(
                    EXIT_STREAM,
                    "stream_start_failed",
                    redact_secrets(config, &format!("{e:#}")),
                    None,
                )),
            }
        }
        AgentRequest::StreamStop => {
            let Some(eng) = engine else {
                return err_outcome(AgentResponse::err(
                    EXIT_OWNER,
                    "owner_not_running",
                    "Kastro no está abierto.",
                    None,
                ));
            };
            if !eng.is_streaming() {
                return ok_outcome(
                    false,
                    json!({ "streaming": false }),
                    None,
                    SyncMask::default(),
                );
            }
            eng.stop_stream();
            ok_outcome(
                true,
                json!({ "streaming": false }),
                Some("Agente: transmisión detenida".into()),
                SyncMask {
                    stream_state: true,
                    ..Default::default()
                },
            )
        }
        AgentRequest::StreamResync => {
            let Some(eng) = engine else {
                return err_outcome(AgentResponse::err(
                    EXIT_OWNER,
                    "owner_not_running",
                    "Kastro no está abierto.",
                    None,
                ));
            };
            let requested = eng.resync_stream();
            ok_outcome(
                requested,
                json!({ "resync_requested": requested }),
                requested.then(|| "Agente: resincronización".into()),
                SyncMask::default(),
            )
        }
        AgentRequest::RecordStart => {
            let Some(eng) = engine else {
                return err_outcome(AgentResponse::err(
                    EXIT_OWNER,
                    "owner_not_running",
                    "Kastro no está abierto.",
                    None,
                ));
            };
            if eng.is_recording() {
                return ok_outcome(
                    false,
                    json!({ "recording": true }),
                    None,
                    SyncMask::default(),
                );
            }
            match eng.start_record(config) {
                Ok(path) => ok_outcome(
                    true,
                    json!({ "recording": true, "path": path.to_string_lossy() }),
                    Some("Agente: grabación iniciada".into()),
                    SyncMask {
                        stream_state: true,
                        ..Default::default()
                    },
                ),
                Err(e) => err_outcome(AgentResponse::err(
                    EXIT_STREAM,
                    "record_start_failed",
                    format!("{e:#}"),
                    None,
                )),
            }
        }
        AgentRequest::RecordStop => {
            let Some(eng) = engine else {
                return err_outcome(AgentResponse::err(
                    EXIT_OWNER,
                    "owner_not_running",
                    "Kastro no está abierto.",
                    None,
                ));
            };
            if !eng.is_recording() {
                return ok_outcome(
                    false,
                    json!({ "recording": false }),
                    None,
                    SyncMask::default(),
                );
            }
            let path = eng.stop_record();
            ok_outcome(
                true,
                json!({
                    "recording": false,
                    "path": path.map(|p| p.to_string_lossy().into_owned()),
                }),
                Some("Agente: grabación detenida".into()),
                SyncMask {
                    stream_state: true,
                    ..Default::default()
                },
            )
        }
        AgentRequest::SceneList => ok_outcome(
            false,
            json!({
                "active_scene": config.active_scene,
                "scenes": config.scenes.iter().map(|s| json!({
                    "id": s.id,
                    "name": s.name,
                    "active": s.id == config.active_scene,
                    "source_count": s.sources.len(),
                })).collect::<Vec<_>>(),
            }),
            None,
            SyncMask::default(),
        ),
        AgentRequest::SceneGet { scene } => match find_scene_index(config, Some(scene)) {
            Ok(idx) => ok_outcome(
                false,
                serde_json::to_value(&config.scenes[idx]).unwrap_or(Value::Null),
                None,
                SyncMask::default(),
            ),
            Err(e) => err_outcome(e),
        },
        AgentRequest::SceneCreate { name, activate } => {
            let trimmed = name.trim();
            if trimmed.is_empty() {
                return err_outcome(AgentResponse::err(
                    EXIT_USAGE,
                    "empty_name",
                    "El nombre de la escena no puede estar vacío.",
                    None,
                ));
            }
            let scene = Scene::new(trimmed);
            let id = scene.id;
            config.scenes.push(scene);
            if *activate {
                config.active_scene = id;
            }
            config.normalize();
            ok_outcome(
                true,
                json!({ "id": id, "name": trimmed, "active": config.active_scene == id }),
                Some(format!("Agente: escena '{trimmed}' creada")),
                SyncMask {
                    scenes: true,
                    save: true,
                    ..Default::default()
                },
            )
        }
        AgentRequest::SceneDelete { scene } => {
            if config.scenes.len() <= 1 {
                return err_outcome(AgentResponse::err(
                    EXIT_USAGE,
                    "last_scene",
                    "No se puede eliminar la última escena.",
                    None,
                ));
            }
            match find_scene_index(config, Some(scene)) {
                Ok(idx) => {
                    let removed = config.scenes.remove(idx);
                    if config.active_scene == removed.id {
                        config.active_scene = config.scenes[0].id;
                    }
                    config.normalize();
                    ok_outcome(
                        true,
                        json!({
                            "deleted_id": removed.id,
                            "deleted_name": removed.name,
                            "active_scene": config.active_scene,
                        }),
                        Some(format!("Agente: escena '{}' eliminada", removed.name)),
                        SyncMask {
                            scenes: true,
                            save: true,
                            ..Default::default()
                        },
                    )
                }
                Err(e) => err_outcome(e),
            }
        }
        AgentRequest::SceneRename { scene, name } => {
            let trimmed = name.trim();
            if trimmed.is_empty() {
                return err_outcome(AgentResponse::err(
                    EXIT_USAGE,
                    "empty_name",
                    "El nuevo nombre no puede estar vacío.",
                    None,
                ));
            }
            match find_scene_index(config, Some(scene)) {
                Ok(idx) => {
                    config.scenes[idx].name = trimmed.to_string();
                    let id = config.scenes[idx].id;
                    config.normalize();
                    ok_outcome(
                        true,
                        json!({ "id": id, "name": trimmed }),
                        Some(format!("Agente: escena renombrada a '{trimmed}'")),
                        SyncMask {
                            scenes: true,
                            save: true,
                            ..Default::default()
                        },
                    )
                }
                Err(e) => err_outcome(e),
            }
        }
        AgentRequest::SceneDuplicate {
            scene,
            name,
            activate,
        } => match find_scene_index(config, Some(scene)) {
            Ok(idx) => {
                let mut cloned = config.scenes[idx].clone();
                cloned.id = new_id();
                cloned.name = name
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .unwrap_or_else(|| format!("{} (copia)", cloned.name));
                for src in &mut cloned.sources {
                    src.id = new_id();
                }
                let id = cloned.id;
                let new_name = cloned.name.clone();
                config.scenes.push(cloned);
                if *activate {
                    config.active_scene = id;
                }
                config.normalize();
                ok_outcome(
                    true,
                    json!({ "id": id, "name": new_name, "active": config.active_scene == id }),
                    Some(format!("Agente: escena '{new_name}' duplicada")),
                    SyncMask {
                        scenes: true,
                        save: true,
                        ..Default::default()
                    },
                )
            }
            Err(e) => err_outcome(e),
        },
        AgentRequest::SceneSet { scene } => match find_scene_index(config, Some(scene)) {
            Ok(idx) => {
                let id = config.scenes[idx].id;
                let name = config.scenes[idx].name.clone();
                let changed = config.active_scene != id;
                config.active_scene = id;
                config.normalize();
                ok_outcome(
                    changed,
                    json!({ "active_scene": id, "name": name }),
                    changed.then(|| format!("Agente: escena '{name}'")),
                    SyncMask {
                        scenes: changed,
                        save: changed,
                        ..Default::default()
                    },
                )
            }
            Err(e) => err_outcome(e),
        },
        AgentRequest::TransitionSet { kind, duration_ms } => {
            if let Some(k) = kind {
                config.transition.kind = *k;
            }
            if let Some(ms) = duration_ms {
                config.transition.duration_ms = (*ms).clamp(50, 5000);
            }
            config.normalize();
            ok_outcome(
                true,
                serde_json::to_value(config.transition).unwrap_or(Value::Null),
                Some("Agente: transición actualizada".into()),
                SyncMask {
                    transition: true,
                    save: true,
                    ..Default::default()
                },
            )
        }
        AgentRequest::SourceList { scene } => match find_scene_index(config, scene.as_deref()) {
            Ok(idx) => {
                let s = &config.scenes[idx];
                ok_outcome(
                    false,
                    json!({
                        "scene_id": s.id,
                        "scene_name": s.name,
                        "sources": s.sources,
                    }),
                    None,
                    SyncMask::default(),
                )
            }
            Err(e) => err_outcome(e),
        },
        AgentRequest::SourceGet { scene, source } => {
            let idx = match find_scene_index(config, scene.as_deref()) {
                Ok(i) => i,
                Err(e) => return err_outcome(e),
            };
            match find_source_index(&config.scenes[idx], source) {
                Ok(si) => ok_outcome(
                    false,
                    serde_json::to_value(&config.scenes[idx].sources[si]).unwrap_or(Value::Null),
                    None,
                    SyncMask::default(),
                ),
                Err(e) => err_outcome(e),
            }
        }
        AgentRequest::SourceAdd {
            scene,
            name,
            kind,
            params,
        } => {
            let idx = match find_scene_index(config, scene.as_deref()) {
                Ok(i) => i,
                Err(e) => return err_outcome(e),
            };
            let source_kind = match build_source_kind(kind, params) {
                Ok(k) => k,
                Err(e) => return err_outcome(e),
            };
            let canvas = config.canvas_size(Canvas::Main);
            let label = name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(kind.as_str());
            let mut src = Source::new(label, source_kind, canvas);
            if let Some(x) = params.get("x").and_then(Value::as_f64) {
                src.x = x as f32;
            }
            if let Some(y) = params.get("y").and_then(Value::as_f64) {
                src.y = y as f32;
            }
            if let Some(w) = params.get("w").and_then(Value::as_f64) {
                src.w = (w as f32).max(1.0);
            }
            if let Some(h) = params.get("h").and_then(Value::as_f64) {
                src.h = (h as f32).max(1.0);
            }
            if let Some(v) = params.get("visible").and_then(Value::as_bool) {
                src.visible = v;
            }
            if let Some(o) = params.get("opacity").and_then(Value::as_f64) {
                src.opacity = (o as f32).clamp(0.0, 1.0);
            }
            let created_name = src.name.clone();
            let src_id = src.id;
            config.scenes[idx].sources.push(src);
            config.normalize();
            ok_outcome(
                true,
                stored_source_json(config, idx, src_id),
                Some(format!("Agente: fuente '{created_name}' añadida")),
                SyncMask {
                    scenes: true,
                    save: true,
                    ..Default::default()
                },
            )
        }
        AgentRequest::SourceRemove { scene, source } => {
            let idx = match find_scene_index(config, scene.as_deref()) {
                Ok(i) => i,
                Err(e) => return err_outcome(e),
            };
            let si = match find_source_index(&config.scenes[idx], source) {
                Ok(i) => i,
                Err(e) => return err_outcome(e),
            };
            let removed = config.scenes[idx].sources.remove(si);
            config.normalize();
            ok_outcome(
                true,
                json!({ "deleted_id": removed.id, "deleted_name": removed.name }),
                Some(format!("Agente: fuente '{}' eliminada", removed.name)),
                SyncMask {
                    scenes: true,
                    save: true,
                    ..Default::default()
                },
            )
        }
        AgentRequest::SourceRename {
            scene,
            source,
            name,
        } => {
            let trimmed = name.trim();
            if trimmed.is_empty() {
                return err_outcome(AgentResponse::err(
                    EXIT_USAGE,
                    "empty_name",
                    "El nuevo nombre no puede estar vacío.",
                    None,
                ));
            }
            let idx = match find_scene_index(config, scene.as_deref()) {
                Ok(i) => i,
                Err(e) => return err_outcome(e),
            };
            let si = match find_source_index(&config.scenes[idx], source) {
                Ok(i) => i,
                Err(e) => return err_outcome(e),
            };
            config.scenes[idx].sources[si].name = trimmed.to_string();
            let id = config.scenes[idx].sources[si].id;
            config.normalize();
            ok_outcome(
                true,
                json!({ "id": id, "name": trimmed }),
                Some(format!("Agente: fuente renombrada a '{trimmed}'")),
                SyncMask {
                    scenes: true,
                    save: true,
                    ..Default::default()
                },
            )
        }
        AgentRequest::SourceReorder {
            scene,
            source,
            index,
            to_front,
            to_back,
            onto,
        } => {
            let idx = match find_scene_index(config, scene.as_deref()) {
                Ok(i) => i,
                Err(e) => return err_outcome(e),
            };
            let si = match find_source_index(&config.scenes[idx], source) {
                Ok(i) => i,
                Err(e) => return err_outcome(e),
            };
            let src_id = config.scenes[idx].sources[si].id;
            let len = config.scenes[idx].sources.len();
            let target_idx = if let Some(onto_sel) = onto {
                match find_source_index(&config.scenes[idx], onto_sel) {
                    Ok(i) => i,
                    Err(e) => return err_outcome(e),
                }
            } else if *to_front {
                len.saturating_sub(1)
            } else if *to_back {
                0
            } else if let Some(i) = index {
                (*i).min(len.saturating_sub(1))
            } else {
                return err_outcome(AgentResponse::err(
                    EXIT_USAGE,
                    "missing_target",
                    "Indica --index N, --front, --back o --onto <fuente>.",
                    None,
                ));
            };
            let changed = si != target_idx;
            if changed {
                let item = config.scenes[idx].sources.remove(si);
                config.scenes[idx].sources.insert(target_idx, item);
                config.normalize();
            }
            ok_outcome(
                changed,
                json!({ "id": src_id, "index": target_idx }),
                changed.then(|| "Agente: orden de capas actualizado".into()),
                SyncMask {
                    scenes: changed,
                    save: changed,
                    ..Default::default()
                },
            )
        }
        AgentRequest::SourceTransform {
            scene,
            source,
            canvas,
            x,
            y,
            w,
            h,
            opacity,
            visible,
            locked,
            preset,
        } => {
            let idx = match find_scene_index(config, scene.as_deref()) {
                Ok(i) => i,
                Err(e) => return err_outcome(e),
            };
            let si = match find_source_index(&config.scenes[idx], source) {
                Ok(i) => i,
                Err(e) => return err_outcome(e),
            };
            let main_size = config.canvas_size(Canvas::Main);
            let target_canvas: Canvas = (*canvas).into();
            let (cw, ch) = config.canvas_size(target_canvas);
            let src = &mut config.scenes[idx].sources[si];

            if let Some(op) = opacity {
                src.opacity = op.clamp(0.0, 1.0);
            }
            if let Some(lk) = locked {
                src.locked = *lk;
            }
            match target_canvas {
                Canvas::Main => {
                    if let Some(p) = preset {
                        let (px, py, pw, ph) = apply_preset(*p, cw as f32, ch as f32, src.w, src.h);
                        src.x = px;
                        src.y = py;
                        src.w = pw;
                        src.h = ph;
                    }
                    if let Some(v) = x {
                        src.x = *v;
                    }
                    if let Some(v) = y {
                        src.y = *v;
                    }
                    if let Some(v) = w {
                        src.w = v.max(1.0);
                    }
                    if let Some(v) = h {
                        src.h = v.max(1.0);
                    }
                    if let Some(v) = visible {
                        src.visible = *v;
                    }
                }
                Canvas::Vertical => {
                    let layout = src.vertical.get_or_insert_with(|| {
                        let base = Layout {
                            x: src.x,
                            y: src.y,
                            w: src.w,
                            h: src.h,
                            crop: src.crop,
                            visible: src.visible,
                        };
                        base.mapped(main_size, (cw, ch))
                    });
                    if let Some(p) = preset {
                        let (px, py, pw, ph) =
                            apply_preset(*p, cw as f32, ch as f32, layout.w, layout.h);
                        layout.x = px;
                        layout.y = py;
                        layout.w = pw;
                        layout.h = ph;
                    }
                    if let Some(v) = x {
                        layout.x = *v;
                    }
                    if let Some(v) = y {
                        layout.y = *v;
                    }
                    if let Some(v) = w {
                        layout.w = v.max(1.0);
                    }
                    if let Some(v) = h {
                        layout.h = v.max(1.0);
                    }
                    if let Some(v) = visible {
                        layout.visible = *v;
                    }
                }
            }
            let (src_name, src_id) = (src.name.clone(), src.id);
            config.normalize();
            let out = stored_source_json(config, idx, src_id);
            ok_outcome(
                true,
                out,
                Some(format!("Agente: transform '{src_name}'")),
                SyncMask {
                    scenes: true,
                    save: true,
                    ..Default::default()
                },
            )
        }
        AgentRequest::SourceCrop {
            scene,
            source,
            canvas,
            left,
            top,
            right,
            bottom,
            reset,
        } => {
            let idx = match find_scene_index(config, scene.as_deref()) {
                Ok(i) => i,
                Err(e) => return err_outcome(e),
            };
            let si = match find_source_index(&config.scenes[idx], source) {
                Ok(i) => i,
                Err(e) => return err_outcome(e),
            };
            let main_size = config.canvas_size(Canvas::Main);
            let target_canvas: Canvas = (*canvas).into();
            let vert_size = config.canvas_size(Canvas::Vertical);
            let src = &mut config.scenes[idx].sources[si];
            let crop = match target_canvas {
                Canvas::Main => &mut src.crop,
                Canvas::Vertical => {
                    let layout = src.vertical.get_or_insert_with(|| {
                        Layout {
                            x: src.x,
                            y: src.y,
                            w: src.w,
                            h: src.h,
                            crop: src.crop,
                            visible: src.visible,
                        }
                        .mapped(main_size, vert_size)
                    });
                    &mut layout.crop
                }
            };
            if *reset {
                *crop = Crop::default();
            }
            if let Some(v) = left {
                crop.left = v.max(0.0);
            }
            if let Some(v) = top {
                crop.top = v.max(0.0);
            }
            if let Some(v) = right {
                crop.right = v.max(0.0);
            }
            if let Some(v) = bottom {
                crop.bottom = v.max(0.0);
            }
            let (src_name, src_id) = (src.name.clone(), src.id);
            config.normalize();
            let out = stored_source_json(config, idx, src_id);
            ok_outcome(
                true,
                out,
                Some(format!("Agente: recorte '{src_name}'")),
                SyncMask {
                    scenes: true,
                    save: true,
                    ..Default::default()
                },
            )
        }
        AgentRequest::SourceEffects {
            scene,
            source,
            mask,
            radius,
            border_width,
            border_rgb,
            shadow,
            remove_background,
            fast_cutout,
            reset,
        } => {
            let idx = match find_scene_index(config, scene.as_deref()) {
                Ok(i) => i,
                Err(e) => return err_outcome(e),
            };
            let si = match find_source_index(&config.scenes[idx], source) {
                Ok(i) => i,
                Err(e) => return err_outcome(e),
            };
            let src = &mut config.scenes[idx].sources[si];
            if *reset {
                src.effects = Effects::default();
            }
            if let Some(v) = mask {
                src.effects.mask = *v;
            }
            if let Some(v) = radius {
                src.effects.radius = v.clamp(0.0, 500.0);
            }
            if let Some(v) = border_width {
                src.effects.border_width = v.clamp(0.0, 64.0);
            }
            if let Some(v) = border_rgb {
                src.effects.border_rgb = *v & 0x00FF_FFFF;
            }
            if let Some(v) = shadow {
                src.effects.shadow = *v;
            }
            if let Some(v) = remove_background {
                src.effects.remove_background = *v;
            }
            if let Some(v) = fast_cutout {
                src.effects.fast_cutout = *v;
            }
            let (src_name, src_id) = (src.name.clone(), src.id);
            config.normalize();
            let out = stored_source(config, idx, src_id)
                .and_then(|s| serde_json::to_value(&s.effects).ok())
                .unwrap_or(Value::Null);
            ok_outcome(
                true,
                out,
                Some(format!("Agente: efectos '{src_name}'")),
                SyncMask {
                    scenes: true,
                    save: true,
                    ..Default::default()
                },
            )
        }
        AgentRequest::SourceProps {
            scene,
            source,
            params,
        } => {
            let idx = match find_scene_index(config, scene.as_deref()) {
                Ok(i) => i,
                Err(e) => return err_outcome(e),
            };
            let si = match find_source_index(&config.scenes[idx], source) {
                Ok(i) => i,
                Err(e) => return err_outcome(e),
            };
            // Se valida antes de tocar la fuente: un error no deja cambios a medias.
            let countdown = match params.get("countdown").and_then(Value::as_str) {
                None => None,
                Some(action) => match action.to_ascii_lowercase().as_str() {
                    "start" => Some(CountdownAction::Start),
                    "pause" => Some(CountdownAction::Pause),
                    "reset" => Some(CountdownAction::Reset),
                    _ => {
                        return err_outcome(AgentResponse::err(
                            EXIT_USAGE,
                            "invalid_countdown_action",
                            "Usa --countdown start|pause|reset.",
                            None,
                        ));
                    }
                },
            };
            let src = &mut config.scenes[idx].sources[si];
            let str_opt = |k: &str| params.get(k).and_then(Value::as_str).map(String::from);
            let u32_opt = |k: &str| params.get(k).and_then(Value::as_u64).map(|v| v as u32);
            let u64_opt = |k: &str| params.get(k).and_then(Value::as_u64);
            let f32_opt = |k: &str| params.get(k).and_then(Value::as_f64).map(|v| v as f32);
            let bool_opt = |k: &str| params.get(k).and_then(Value::as_bool);

            match &mut src.kind {
                SourceKind::Text { text, size, rgb } => {
                    if let Some(v) = str_opt("text") {
                        *text = v;
                    }
                    if let Some(v) = f32_opt("size") {
                        *size = v.clamp(8.0, 400.0);
                    }
                    if let Some(v) = params.get("rgb").and_then(parse_hex_rgb) {
                        *rgb = v;
                    }
                }
                SourceKind::Browser(b) => {
                    if let Some(v) = str_opt("url") {
                        b.url = v;
                    }
                    if let Some(v) = str_opt("css") {
                        b.css = v;
                    }
                    if let Some(v) = u32_opt("browser_width").or_else(|| u32_opt("width")) {
                        b.width = v.clamp(64, 7680);
                    }
                    if let Some(v) = u32_opt("browser_height").or_else(|| u32_opt("height")) {
                        b.height = v.clamp(64, 4320);
                    }
                    if let Some(v) = u32_opt("fps") {
                        b.fps = v.clamp(1, 60);
                    }
                    if let Some(v) = bool_opt("adaptive_fps") {
                        b.adaptive_fps = v;
                    }
                }
                SourceKind::Color { rgb } => {
                    if let Some(v) = params.get("rgb").and_then(parse_hex_rgb) {
                        *rgb = v;
                    }
                }
                SourceKind::Image { path } => {
                    if let Some(v) = str_opt("path") {
                        *path = v;
                    }
                }
                SourceKind::Video {
                    path,
                    looping,
                    muted,
                } => {
                    if let Some(v) = str_opt("path") {
                        *path = v;
                    }
                    if let Some(v) = bool_opt("looping") {
                        *looping = v;
                    }
                    if let Some(v) = bool_opt("muted") {
                        *muted = v;
                    }
                }
                SourceKind::Camera { device_id } => {
                    if let Some(v) = str_opt("device_id") {
                        *device_id = v;
                    }
                }
                SourceKind::Display {
                    display_id,
                    show_cursor,
                    uuid,
                } => {
                    if let Some(v) = u32_opt("display_id") {
                        *display_id = v;
                    }
                    if let Some(v) = bool_opt("show_cursor") {
                        *show_cursor = v;
                    }
                    if let Some(v) = str_opt("uuid") {
                        *uuid = if v.is_empty() { None } else { Some(v) };
                    }
                }
                SourceKind::Window { window_id, title } => {
                    if let Some(v) = u32_opt("window_id") {
                        *window_id = v;
                    }
                    if let Some(v) = str_opt("title") {
                        *title = v;
                    }
                }
                SourceKind::Countdown(c) => {
                    if let Some(secs) = u64_opt("duration_secs") {
                        c.duration_secs = secs.clamp(1, crate::config::COUNTDOWN_MAX_SECS);
                    }
                    if let Some(v) = bool_opt("auto_start") {
                        c.auto_start = v;
                    }
                    if let Some(v) = bool_opt("auto_reset") {
                        c.auto_reset = v;
                    }
                    match countdown {
                        Some(CountdownAction::Start) => c.start(now_ms()),
                        Some(CountdownAction::Pause) => c.pause(now_ms()),
                        Some(CountdownAction::Reset) => c.reset(),
                        None => {}
                    }
                }
                SourceKind::Chat(_) | SourceKind::ChatFeed(_) | SourceKind::TwitchAlerts(_) => {
                    return err_outcome(AgentResponse::err(
                        EXIT_USAGE,
                        "use_source_patch",
                        "Para propiedades avanzadas de chat/alertas usa `source patch --patch-json`.",
                        None,
                    ));
                }
            }
            let (src_name, src_id) = (src.name.clone(), src.id);
            config.normalize();
            let out = stored_source_json(config, idx, src_id);
            ok_outcome(
                true,
                out,
                Some(format!("Agente: props '{src_name}'")),
                SyncMask {
                    scenes: true,
                    save: true,
                    ..Default::default()
                },
            )
        }
        AgentRequest::SourcePatch {
            scene,
            source,
            patch,
        } => {
            if !patch.is_object() {
                return err_outcome(AgentResponse::err(
                    EXIT_USAGE,
                    "invalid_patch",
                    "El parche debe ser un objeto JSON.",
                    None,
                ));
            }
            let idx = match find_scene_index(config, scene.as_deref()) {
                Ok(i) => i,
                Err(e) => return err_outcome(e),
            };
            let si = match find_source_index(&config.scenes[idx], source) {
                Ok(i) => i,
                Err(e) => return err_outcome(e),
            };
            let original_id = config.scenes[idx].sources[si].id;
            let mut merged =
                serde_json::to_value(&config.scenes[idx].sources[si]).unwrap_or(Value::Null);
            deep_merge_json(&mut merged, patch);
            match serde_json::from_value::<Source>(merged) {
                Ok(mut updated) => {
                    updated.id = original_id;
                    let src_name = updated.name.clone();
                    config.scenes[idx].sources[si] = updated;
                    config.normalize();
                    let out = stored_source_json(config, idx, original_id);
                    ok_outcome(
                        true,
                        out,
                        Some(format!("Agente: patch '{src_name}'")),
                        SyncMask {
                            scenes: true,
                            save: true,
                            ..Default::default()
                        },
                    )
                }
                Err(e) => err_outcome(AgentResponse::err(
                    EXIT_USAGE,
                    "invalid_patch_schema",
                    format!("El parche JSON no produce una fuente válida: {e}"),
                    None,
                )),
            }
        }
        AgentRequest::AudioGet => ok_outcome(
            false,
            serde_json::to_value(&config.audio).unwrap_or(Value::Null),
            None,
            SyncMask::default(),
        ),
        AgentRequest::AudioSet {
            mic_enabled,
            mic_device,
            mic_volume,
            mic_muted,
            voice_processing,
            system_enabled,
            system_volume,
            system_muted,
        } => {
            if let Some(v) = mic_enabled {
                config.audio.mic_enabled = *v;
            }
            if let Some(dev) = mic_device {
                config.audio.mic_device = dev.clone();
            }
            if let Some(v) = mic_volume {
                config.audio.mic_volume = v.clamp(0.0, 1.5);
            }
            if let Some(v) = mic_muted {
                config.audio.mic_muted = *v;
            }
            if let Some(v) = voice_processing {
                config.audio.voice_processing = *v;
            }
            if let Some(v) = system_enabled {
                config.audio.system_enabled = *v;
            }
            if let Some(v) = system_volume {
                config.audio.system_volume = v.clamp(0.0, 1.5);
            }
            if let Some(v) = system_muted {
                config.audio.system_muted = *v;
            }
            config.normalize();
            ok_outcome(
                true,
                serde_json::to_value(&config.audio).unwrap_or(Value::Null),
                Some("Agente: audio actualizado".into()),
                SyncMask {
                    audio: true,
                    save: true,
                    ..Default::default()
                },
            )
        }
        AgentRequest::VideoSet {
            width,
            height,
            fps,
            eco_preview,
            vertical_enabled,
            vertical_width,
            vertical_height,
            vertical_bitrate_kbps,
        } => {
            let live = engine.is_some_and(|e| e.is_streaming() || e.is_recording());
            let changes_stream_geometry = width.is_some()
                || height.is_some()
                || fps.is_some()
                || vertical_enabled.is_some()
                || vertical_width.is_some()
                || vertical_height.is_some();
            if live && changes_stream_geometry {
                return err_outcome(AgentResponse::err(
                    EXIT_STREAM,
                    "needs_stop",
                    "No se puede cambiar resolución, FPS o lienzo vertical mientras se emite o graba.",
                    None,
                ));
            }
            let mut sync = SyncMask {
                save: true,
                ..Default::default()
            };
            if let Some(w) = width {
                config.video.width = *w;
                sync.video = true;
            }
            if let Some(h) = height {
                config.video.height = *h;
                sync.video = true;
            }
            if let Some(f) = fps {
                config.video.fps = *f;
                sync.video = true;
            }
            if let Some(v) = eco_preview {
                config.video.eco_preview = *v;
                sync.video = true;
            }
            if let Some(v) = vertical_enabled {
                config.vertical.enabled = *v;
                sync.vertical = true;
            }
            if let Some(w) = vertical_width {
                config.vertical.width = *w;
                sync.vertical = true;
            }
            if let Some(h) = vertical_height {
                config.vertical.height = *h;
                sync.vertical = true;
            }
            if let Some(b) = vertical_bitrate_kbps {
                config.vertical.bitrate_kbps = *b;
                sync.vertical = true;
            }
            config.normalize();
            ok_outcome(
                true,
                json!({ "video": config.video, "vertical": config.vertical }),
                Some("Agente: vídeo actualizado".into()),
                sync,
            )
        }
        AgentRequest::OutputSet {
            video_bitrate_kbps,
            audio_bitrate_kbps,
            keyframe_interval_sec,
            record_dir,
            auto_reconnect,
            dynamic_bitrate,
        } => {
            if let Some(v) = video_bitrate_kbps {
                config.output.video_bitrate_kbps = *v;
            }
            if let Some(v) = audio_bitrate_kbps {
                config.output.audio_bitrate_kbps = *v;
            }
            if let Some(v) = keyframe_interval_sec {
                config.output.keyframe_interval_sec = *v;
            }
            if let Some(dir) = record_dir {
                config.output.record_dir = dir.clone();
            }
            if let Some(v) = auto_reconnect {
                config.output.auto_reconnect = *v;
            }
            if let Some(v) = dynamic_bitrate {
                config.output.dynamic_bitrate = *v;
            }
            config.normalize();
            ok_outcome(
                true,
                serde_json::to_value(&config.output).unwrap_or(Value::Null),
                Some("Agente: salida actualizada".into()),
                SyncMask {
                    save: true,
                    ..Default::default()
                },
            )
        }
        AgentRequest::DestinationsList => ok_outcome(
            false,
            redacted_config(config)
                .get("destinations")
                .cloned()
                .unwrap_or_else(|| json!([])),
            None,
            SyncMask::default(),
        ),
        AgentRequest::DestinationAdd {
            platform,
            name,
            server,
            canvas,
            enabled,
            key,
        } => {
            let mut dest = Destination::new(*platform);
            if let Some(n) = name.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                dest.name = n.to_string();
            }
            if let Some(s) = server {
                dest.server = s.trim().to_string();
            }
            if let Some(c) = canvas {
                dest.canvas = (*c).into();
            }
            if let Some(k) = key {
                dest.key = k.trim().to_string();
            }
            if let Some(en) = enabled {
                dest.enabled = *en;
            }
            let id = dest.id;
            let label = dest.name.clone();
            let key_len = dest.key.len();
            config.destinations.push(dest);
            config.normalize();
            let live = broadcasting(engine);
            if let Some((eng, _)) = &live
                && let Some(added) = config.destinations.iter().find(|d| d.id == id)
                && added.enabled
                && let Err(e) = eng.add_destination(added, config)
            {
                let failed = destination_start_failed(config, &e);
                config.destinations.retain(|d| d.id != id);
                return failed;
            }
            ok_outcome(
                true,
                json!({
                    "id": id,
                    "name": label,
                    "key_present": key_len > 0,
                    "key_len": key_len,
                }),
                Some(format!("Agente: destino '{label}' añadido")),
                SyncMask {
                    stream_state: live.is_some(),
                    save: true,
                    ..Default::default()
                },
            )
        }
        AgentRequest::DestinationSet {
            dest,
            enabled,
            name,
            server,
            canvas,
            bandwidth_test,
            key,
        } => {
            let idx = match find_dest_index(config, dest) {
                Ok(i) => i,
                Err(e) => return err_outcome(e),
            };
            let previous = config.destinations[idx].clone();
            let mut updated = previous.clone();
            let d = &mut updated;
            if let Some(en) = enabled {
                d.enabled = *en;
            }
            if let Some(n) = name.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                d.name = n.to_string();
            }
            if let Some(s) = server {
                d.server = s.trim().to_string();
            }
            if let Some(c) = canvas {
                d.canvas = (*c).into();
            }
            if let Some(bt) = bandwidth_test {
                d.bandwidth_test = *bt;
            }
            if let Some(k) = key {
                d.key = k.trim().to_string();
            }
            let id = d.id;
            let label = d.name.clone();
            let is_enabled = d.enabled;
            let key_len = d.key.len();
            // Con el directo en marcha, el motor tiene que seguir a la configuración.
            let live = broadcasting(engine);
            let reconnects = (&updated.server, &updated.key, updated.canvas)
                != (&previous.server, &previous.key, previous.canvas)
                || updated.bandwidth_test != previous.bandwidth_test;
            let sending = live.as_ref().is_some_and(|(_, ids)| ids.contains(&id));
            if let Some((_, ids)) = &live
                && sending
            {
                if !is_enabled && ids.iter().all(|other| *other == id) {
                    return last_live_destination(&label);
                }
                if is_enabled && reconnects {
                    return err_outcome(AgentResponse::err(
                        EXIT_STREAM,
                        "destination_live",
                        format!(
                            "'{label}' está en directo: desactívalo antes de cambiar servidor, clave, lienzo o modo de prueba."
                        ),
                        None,
                    ));
                }
            }
            config.destinations[idx] = updated;
            config.normalize();
            if let Some((eng, _)) = &live {
                if sending && !is_enabled {
                    eng.remove_destination(id);
                } else if !sending
                    && is_enabled
                    && (reconnects || !previous.enabled)
                    && let Err(e) = eng.add_destination(&config.destinations[idx], config)
                {
                    let failed = destination_start_failed(config, &e);
                    config.destinations[idx] = previous;
                    return failed;
                }
            }
            ok_outcome(
                true,
                json!({
                    "id": id,
                    "name": label,
                    "enabled": is_enabled,
                    "key_present": key_len > 0,
                    "key_len": key_len,
                }),
                Some(format!("Agente: destino '{label}' actualizado")),
                SyncMask {
                    stream_state: live.is_some(),
                    save: true,
                    ..Default::default()
                },
            )
        }
        AgentRequest::DestinationRemove { dest } => {
            let idx = match find_dest_index(config, dest) {
                Ok(i) => i,
                Err(e) => return err_outcome(e),
            };
            let live = broadcasting(engine);
            let target = &config.destinations[idx];
            if let Some((eng, ids)) = &live
                && ids.contains(&target.id)
            {
                if ids.iter().all(|other| *other == target.id) {
                    return last_live_destination(&target.name);
                }
                eng.remove_destination(target.id);
            }
            let removed = config.destinations.remove(idx);
            config.normalize();
            ok_outcome(
                true,
                json!({ "deleted_id": removed.id, "deleted_name": removed.name }),
                Some(format!("Agente: destino '{}' eliminado", removed.name)),
                SyncMask {
                    stream_state: live.is_some(),
                    save: true,
                    ..Default::default()
                },
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene_and_source_full_canvas_parameterization() {
        let mut config = Config::default();

        // Crear escena y activarla
        let created = execute(
            &mut config,
            None,
            &AgentRequest::SceneCreate {
                name: "Coding Live".into(),
                activate: true,
            },
        );
        assert!(created.response.ok);
        assert!(created.response.changed);
        assert_eq!(config.active_scene().name, "Coding Live");

        // Añadir fuente de texto + transform en horizontal y vertical + efectos + props
        let added = execute(
            &mut config,
            None,
            &AgentRequest::SourceAdd {
                scene: None,
                name: Some("Banner".into()),
                kind: "text".into(),
                params: json!({ "text": "Hola", "size": 64.0, "rgb": "#00FFAA" }),
            },
        );
        assert!(added.response.ok);

        let moved = execute(
            &mut config,
            None,
            &AgentRequest::SourceTransform {
                scene: None,
                source: "Banner".into(),
                canvas: CanvasArg::Main,
                x: Some(120.0),
                y: Some(80.0),
                w: Some(500.0),
                h: Some(90.0),
                opacity: Some(0.85),
                visible: Some(true),
                locked: Some(true),
                preset: None,
            },
        );
        assert!(moved.response.ok);

        let vert = execute(
            &mut config,
            None,
            &AgentRequest::SourceTransform {
                scene: None,
                source: "Banner".into(),
                canvas: CanvasArg::Vertical,
                x: None,
                y: None,
                w: None,
                h: None,
                opacity: None,
                visible: Some(true),
                locked: None,
                preset: Some(LayoutPreset::PipBr),
            },
        );
        assert!(vert.response.ok);

        let fx = execute(
            &mut config,
            None,
            &AgentRequest::SourceEffects {
                scene: None,
                source: "Banner".into(),
                mask: Some(Mask::Rounded),
                radius: Some(24.0),
                border_width: Some(3.0),
                border_rgb: Some(0xFF00AA),
                shadow: Some(true),
                remove_background: None,
                fast_cutout: None,
                reset: false,
            },
        );
        assert!(fx.response.ok);

        let patched = execute(
            &mut config,
            None,
            &AgentRequest::SourcePatch {
                scene: None,
                source: "Banner".into(),
                patch: json!({ "opacity": 0.95, "effects": { "radius": 18.0 } }),
            },
        );
        assert!(patched.response.ok);

        let src = &config.active_scene().sources[0];
        assert_eq!(src.name, "Banner");
        assert!((src.x - 120.0).abs() < 0.01);
        assert!((src.opacity - 0.95).abs() < 0.01);
        assert!(src.locked);
        assert!(src.vertical.is_some());
        assert_eq!(src.effects.mask, Mask::Rounded);
        assert!((src.effects.radius - 18.0).abs() < 0.01);
        assert!(src.effects.shadow);
    }

    #[test]
    fn responses_show_what_was_stored() {
        let mut config = Config::default();
        let added = execute(
            &mut config,
            None,
            &AgentRequest::SourceAdd {
                scene: None,
                name: Some("Reloj".into()),
                kind: "countdown".into(),
                params: json!({ "x": 40000.0 }),
            },
        );
        assert_eq!(added.response.data["x"], json!(32768.0));
        let props = |params: Value| AgentRequest::SourceProps {
            scene: None,
            source: "Reloj".into(),
            params,
        };
        let before = serde_json::to_value(&config.scenes).unwrap();
        let bad = json!({ "duration_secs": 61, "countdown": "nope" });
        let rejected = execute(&mut config, None, &props(bad));
        assert_eq!(rejected.response.exit_code, EXIT_USAGE);
        assert_eq!(serde_json::to_value(&config.scenes).unwrap(), before);
        let good = json!({ "duration_secs": 61, "countdown": "start" });
        assert!(execute(&mut config, None, &props(good)).response.ok);
    }

    #[test]
    fn default_microphone_survives_the_ipc_round_trip() {
        for device in [None, Some(None), Some(Some("mic-1".to_string()))] {
            let request = AgentRequest::AudioSet {
                mic_enabled: None,
                mic_device: device.clone(),
                mic_volume: None,
                mic_muted: None,
                voice_processing: None,
                system_enabled: None,
                system_volume: None,
                system_muted: None,
            };
            let wire = serde_json::to_string(&request).unwrap();
            let AgentRequest::AudioSet { mic_device, .. } = serde_json::from_str(&wire).unwrap()
            else {
                panic!("otra orden: {wire}");
            };
            assert_eq!(mic_device, device, "{wire}");
        }
    }

    #[test]
    fn hides_url_credentials_and_configured_keys() {
        use super::super::redact_rtmp_url;
        for (url, shown) in [
            ("rtmp://live.twitch.tv/app", "rtmp://live.twitch.tv/app"),
            (
                "rtmps://live-api-s.facebook.com:443/rtmp/",
                "rtmps://live-api-s.facebook.com:443/rtmp/",
            ),
            (
                "rtmps://example.test/app?token=FAKE_SECRET",
                "rtmps://example.test/app",
            ),
            (
                "rtmp://user:FAKE_SECRET@example.test/app#FAKE_SECRET",
                "rtmp://example.test/app",
            ),
        ] {
            assert_eq!(redact_rtmp_url(url), shown);
        }
        let mut config = Config::default();
        config.destinations[0].key = "FAKE-abcd-1234?backup=1".into();
        assert_eq!(
            redact_secrets(&config, "rechazada: FAKE-abcd-1234 no existe"),
            "rechazada: [REDACTED] no existe"
        );
        config.destinations[0].server = "rtmp://example.test/app/FAKE-abcd-1234".into();
        let shown = execute(&mut config, None, &AgentRequest::ConfigShow);
        assert!(!shown.response.data.to_string().contains("FAKE-abcd-1234"));
    }

    #[test]
    fn redacts_stream_keys_and_tokens_everywhere() {
        let mut config = Config::default();
        let secret = "live_99999999_FAKE_SUPER_SECRET_STREAM_KEY_12345";
        let res = execute(
            &mut config,
            None,
            &AgentRequest::DestinationAdd {
                platform: Platform::Twitch,
                name: Some("Twitch Main".into()),
                server: None,
                canvas: None,
                enabled: Some(true),
                key: Some(secret.into()),
            },
        );
        assert!(res.response.ok);
        let serialized_res = serde_json::to_string(&res.response).unwrap();
        assert!(!serialized_res.contains(secret));

        let shown = execute(&mut config, None, &AgentRequest::ConfigShow);
        let serialized_cfg = serde_json::to_string(&shown.response).unwrap();
        assert!(!serialized_cfg.contains(secret));
        assert!(serialized_cfg.contains("\"key_present\":true"));
    }
}
