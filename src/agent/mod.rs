//! Superficie Agent-First de Kastro: CLI `--json`, servicio de parametrización
//! total del lienzo/motor e IPC local autenticado (sin MCP, sin HTTP).

pub mod cli;
pub mod ipc;
pub mod service;

use crate::config::Config;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const EXIT_OK: i32 = 0;
pub const EXIT_ERR: i32 = 1;
pub const EXIT_USAGE: i32 = 2;
pub const EXIT_NOT_FOUND: i32 = 3;
pub const EXIT_PREFLIGHT: i32 = 4;
pub const EXIT_OWNER: i32 = 5;
pub const EXIT_STREAM: i32 = 6;

/// Punto de entrada CLI desde `main.rs` antes de abrir la GUI.
/// Devuelve `Some(exit_code)` si el proceso se ejecutó como comando CLI.
pub fn try_cli(args: &[String]) -> Option<i32> {
    cli::try_run(args)
}

/// ¿Los argumentos corresponden a un comando CLI (para adjuntar consola en Windows)?
pub fn is_cli_invocation(args: &[String]) -> bool {
    cli::is_cli_invocation(args)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentError {
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentResponse {
    pub ok: bool,
    pub exit_code: i32,
    pub changed: bool,
    pub data: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<AgentError>,
}

impl AgentResponse {
    pub fn ok(changed: bool, data: Value) -> Self {
        Self {
            ok: true,
            exit_code: EXIT_OK,
            changed,
            data,
            error: None,
        }
    }

    pub fn err(
        exit_code: i32,
        code: impl Into<String>,
        message: impl Into<String>,
        details: Option<Value>,
    ) -> Self {
        Self {
            ok: false,
            exit_code,
            changed: false,
            data: Value::Null,
            error: Some(AgentError {
                code: code.into(),
                message: message.into(),
                details,
            }),
        }
    }
}

/// Qué subsistemas de la GUI/Engine deben refrescarse tras ejecutar una orden.
#[derive(Clone, Copy, Debug, Default)]
pub struct SyncMask {
    pub scenes: bool,
    pub audio: bool,
    pub video: bool,
    pub vertical: bool,
    pub transition: bool,
    pub stream_state: bool,
    pub save: bool,
}

pub struct AgentOutcome {
    pub response: AgentResponse,
    pub banner: Option<String>,
    pub sync: SyncMask,
}

/// Serializa `Config` redactando cualquier secreto (claves RTMP, tokens OAuth, client secrets).
pub fn redacted_config(config: &Config) -> Value {
    let destinations: Vec<Value> = config
        .destinations
        .iter()
        .map(|d| {
            json!({
                "id": d.id,
                "platform": d.platform,
                "name": d.name,
                "enabled": d.enabled,
                "server": redact_secrets(config, &redact_rtmp_url(&d.server)),
                "canvas": d.canvas,
                "key_present": !d.key.trim().is_empty(),
                "key_len": d.key.trim().len(),
                "enhanced": d.enhanced,
                "enhanced_vertical": d.enhanced_vertical,
                "bandwidth_test": d.bandwidth_test,
            })
        })
        .collect();

    json!({
        "active_scene": config.active_scene,
        "video": config.video,
        "vertical": config.vertical,
        "transition": config.transition,
        "output": config.output,
        "audio": config.audio,
        "scenes": config.scenes,
        "destinations": destinations,
        "twitch": {
            "connected": config.twitch.is_some(),
            "login": config.twitch.as_ref().map(|t| t.login.clone()),
        },
        "youtube": {
            "connected": config.youtube.is_some(),
            "title": config.youtube.as_ref().map(|y| y.title.clone()),
        },
        "twitch_client_configured": !config.twitch_client.trim().is_empty(),
        "youtube_client_configured": !config.youtube_client.id.trim().is_empty(),
        "hide_notifications": config.hide_notifications,
        "check_updates": config.check_updates,
    })
}

/// Deja solo `esquema://host[:puerto]/ruta`: usuario, contraseña, parámetros y
/// fragmento pueden llevar credenciales.
pub fn redact_rtmp_url(input: &str) -> String {
    let base = input.split(['?', '#']).next().unwrap_or_default();
    let Some((scheme, rest)) = base.split_once("://") else {
        return base.to_string();
    };
    let (authority, path) = match rest.find('/') {
        Some(at) => rest.split_at(at),
        None => (rest, ""),
    };
    let host = authority.rsplit('@').next().unwrap_or_default();
    format!("{scheme}://{host}{path}")
}

/// Como [`redact_log_line`], y además oculta las claves configuradas, tengan el
/// prefijo que tengan: un servidor puede repetirlas en su mensaje de error.
pub fn redact_secrets(config: &Config, text: &str) -> String {
    let mut out = redact_log_line(text);
    for dest in &config.destinations {
        let key = dest.key.trim();
        // La clave completa y, si lleva parámetros, también sin ellos.
        for secret in [key, key.split('?').next().unwrap_or_default()] {
            if secret.len() >= 4 {
                out = out.replace(secret, "[REDACTED]");
            }
        }
    }
    out
}

/// Limpia líneas de log para evitar filtrar claves de transmisión.
pub fn redact_log_line(line: &str) -> String {
    let mut out = line.to_string();
    for prefix in ["live_", "sk_live_", "ya29.", "ghp_"] {
        while let Some(pos) = out.find(prefix) {
            let end = out[pos..]
                .find(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == '&')
                .map(|rel| pos + rel)
                .unwrap_or(out.len());
            out.replace_range(pos..end, "[REDACTED]");
        }
    }
    out
}

/// Esquema auto-descriptivo de la CLI agéntica (`kastro schema --json`).
pub fn schema_json() -> Value {
    json!({
        "contract_version": "1.0",
        "binary": "kastro",
        "version": env!("CARGO_PKG_VERSION"),
        "transport": "cli-json + local-loopback-ipc",
        "exit_codes": {
            "0": "ok (idempotent)",
            "1": "runtime or IO error",
            "2": "usage or invalid argument",
            "3": "entity not found",
            "4": "preflight confirmation required",
            "5": "live GUI owner not running",
            "6": "stream or record operational failure"
        },
        "security_rules": [
            "Never pass stream keys as CLI arguments (--key is rejected).",
            "Provide stream keys only via --key-env <ENV_VAR> or --key-stdin.",
            "All responses redact keys and OAuth tokens (key_present + key_len only)."
        ],
        "commands": {
            "status": "kastro status [--json]",
            "schema": "kastro schema [--json]",
            "preflight": "kastro preflight [--json]",
            "config": "kastro config show [--json]",
            "devices": "kastro devices list [--json]",
            "logs": "kastro logs tail [--lines N] [--json]",
            "stream": [
                "kastro stream start [--confirm-preflight] [--json]",
                "kastro stream stop [--json]",
                "kastro stream resync [--json]"
            ],
            "record": [
                "kastro record start [--json]",
                "kastro record stop [--json]"
            ],
            "scene": [
                "kastro scene list [--json]",
                "kastro scene get <id|name> [--json]",
                "kastro scene create <name> [--activate] [--json]",
                "kastro scene delete <id|name> [--json]",
                "kastro scene rename <id|name> <new-name> [--json]",
                "kastro scene duplicate <id|name> [new-name] [--activate] [--json]",
                "kastro scene set <id|name> [--json]"
            ],
            "transition": [
                "kastro transition set [--kind cut|fade|fade_to_black] [--duration-ms 50..5000] [--json]"
            ],
            "source": [
                "kastro source list [--scene <id|name>] [--json]",
                "kastro source get <id|name> [--scene <id|name>] [--json]",
                "kastro source add <kind> [--name <name>] [--scene <id|name>] [kind-specific flags] [--json]",
                "kastro source remove <id|name> [--scene <id|name>] [--json]",
                "kastro source rename <id|name> <new-name> [--scene <id|name>] [--json]",
                "kastro source reorder <id|name> (--index N | --front | --back | --onto <id|name>) [--scene <id|name>] [--json]",
                "kastro source transform <id|name> [--canvas main|vertical] [--x F] [--y F] [--w F] [--h F] [--opacity 0..1] [--visible true|false] [--locked true|false] [--preset fit|fill|center|pip_br|pip_bl|pip_tr|pip_tl] [--scene <id|name>] [--json]",
                "kastro source crop <id|name> [--canvas main|vertical] [--left F] [--top F] [--right F] [--bottom F] [--reset] [--scene <id|name>] [--json]",
                "kastro source effects <id|name> [--mask none|rounded|circle] [--radius F] [--border-width F] [--border-rgb #RRGGBB] [--shadow true|false] [--remove-background true|false] [--fast-cutout true|false] [--reset] [--scene <id|name>] [--json]",
                "kastro source props <id|name> [--text S] [--size F] [--rgb #RRGGBB] [--url U] [--css S] [--browser-width N] [--browser-height N] [--fps N] [--adaptive-fps true|false] [--path P] [--looping true|false] [--muted true|false] [--device-id ID] [--display-id N] [--show-cursor true|false] [--window-id N] [--title T] [--duration-secs N] [--countdown start|pause|reset] [--auto-start true|false] [--auto-reset true|false] [--scene <id|name>] [--json]",
                "kastro source patch <id|name> --patch-json '<json>' [--scene <id|name>] [--json]"
            ],
            "audio": [
                "kastro audio get [--json]",
                "kastro audio set [--mic-enabled B] [--mic-device ID|default] [--mic-volume 0..1.5] [--mic-muted B] [--voice-processing B] [--system-enabled B] [--system-volume 0..1.5] [--system-muted B] [--json]"
            ],
            "video": [
                "kastro video set [--width N] [--height N] [--fps 24|25|30|50|60] [--eco-preview B] [--vertical-enabled B] [--vertical-width N] [--vertical-height N] [--vertical-bitrate-kbps N] [--json]"
            ],
            "output": [
                "kastro output set [--video-bitrate-kbps N] [--audio-bitrate-kbps N] [--keyframe-interval-sec N] [--record-dir DIR] [--auto-reconnect B] [--dynamic-bitrate B] [--json]"
            ],
            "destinations": [
                "kastro destinations list [--json]",
                "kastro destinations add <youtube|twitch|kick|instagram|tiktok|x|facebook|custom> [--name S] [--server URL] [--canvas main|vertical] [--enabled B] [--key-env VAR | --key-stdin] [--json]",
                "kastro destinations set <id|name> [--enabled B] [--name S] [--server URL] [--canvas main|vertical] [--bandwidth-test B] [--key-env VAR | --key-stdin] [--json]",
                "kastro destinations remove <id|name> [--json]"
            ],
            "import-obs": "kastro import-obs [--profile P] [--scene-collection S] [--scene N] [--dry-run] [--no-secrets] [--json]"
        }
    })
}
