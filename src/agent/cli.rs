//! Parser CLI agéntico (sin dependencias externas, salida JSON determinista).

use super::ipc;
use super::service::{AgentRequest, CanvasArg, LayoutPreset, execute};
use super::{AgentResponse, EXIT_ERR, EXIT_OK, EXIT_USAGE};
use crate::config::{Config, Mask, Platform, TransitionKind, next_save_seq};
use serde_json::{Map, Value, json};
use std::io::Read;

const CLI_COMMANDS: &[&str] = &[
    "--help",
    "-h",
    "help",
    "--version",
    "-V",
    "version",
    "schema",
    "status",
    "preflight",
    "config",
    "devices",
    "logs",
    "stream",
    "record",
    "scene",
    "transition",
    "source",
    "audio",
    "video",
    "output",
    "destinations",
    "dest",
];

pub fn is_cli_invocation(args: &[String]) -> bool {
    let Some(first) = args.get(1) else {
        return false;
    };
    // Solo los flags de GUI de `Shell::new` (`--settings`, `--stream`, `--record`)
    // abren la ventana: lo demás es CLI, incluido un comando mal escrito.
    !(first.starts_with("--settings") || first == "--stream" || first == "--record")
}

pub fn try_run(args: &[String]) -> Option<i32> {
    let first = args.get(1)?;
    // Mantener flags de depuración de GUI existentes sin interceptarlos.
    if first.starts_with("--settings") || first == "--stream" || first == "--record" {
        return None;
    }
    let json_mode = args.iter().any(|a| a == "--json");

    if first == "--help" || first == "-h" || first == "help" {
        if json_mode {
            emit(&AgentResponse::ok(false, super::schema_json()), true);
        } else {
            print_help();
        }
        return Some(EXIT_OK);
    }
    if first == "--version" || first == "-V" || first == "version" {
        if json_mode {
            emit(
                &AgentResponse::ok(
                    false,
                    json!({ "name": "kastro", "version": env!("CARGO_PKG_VERSION") }),
                ),
                true,
            );
        } else {
            println!("kastro {}", env!("CARGO_PKG_VERSION"));
        }
        return Some(EXIT_OK);
    }

    if !CLI_COMMANDS.contains(&first.as_str()) {
        // `--selftest` lo atiende `main` después de esta función.
        if args.iter().any(|a| a == "--selftest") {
            return None;
        }
        // Un comando mal escrito nunca abre la GUI: dejaría colgado al agente.
        let (code, what) = if first.starts_with('-') {
            ("unknown_flag", "Opción desconocida")
        } else {
            ("unknown_command", "Comando desconocido")
        };
        let err = AgentResponse::err(
            EXIT_USAGE,
            code,
            format!("{what} '{first}'. Usa `kastro --help` o `kastro schema --json`."),
            None,
        );
        emit(&err, json_mode);
        return Some(EXIT_USAGE);
    }

    let cleaned: Vec<String> = args[1..]
        .iter()
        .filter(|a| a.as_str() != "--json")
        .cloned()
        .collect();

    let request = match parse_request(&cleaned) {
        Ok(req) => req,
        Err(err) => {
            emit(&err, json_mode);
            return Some(err.exit_code);
        }
    };

    // 1) Si la GUI de Kastro está viva, enviar la orden por IPC para reflejarla en el lienzo en vivo.
    if let Some(live_resp) = ipc::try_send_to_live(&request) {
        let code = live_resp.exit_code;
        emit(&live_resp, json_mode);
        return Some(code);
    }

    // 2) Modo offline: operar sobre `Config::load()` → `normalize()` → `save_seq()`.
    // El bloqueo cubre leer, cambiar y guardar: dos CLI a la vez no se pisan.
    let lock = lock_config();
    let mut config = Config::load();
    let outcome = execute(&mut config, None, &request);
    if outcome.response.ok && outcome.sync.save {
        let saved = match &lock {
            Ok(_) => config.save_seq(next_save_seq()),
            Err(e) => Err(std::io::Error::new(e.kind(), e.to_string())),
        };
        if let Err(e) = saved {
            let err = AgentResponse::err(
                EXIT_ERR,
                "config_save_failed",
                format!("No se pudo guardar config.json: {e}"),
                None,
            );
            emit(&err, json_mode);
            return Some(EXIT_ERR);
        }
    }
    let code = outcome.response.exit_code;
    emit(&outcome.response, json_mode);
    Some(code)
}

/// Bloqueo entre procesos junto a `config.json`; se suelta al cerrar el archivo.
fn lock_config() -> std::io::Result<std::fs::File> {
    let path = Config::path().with_extension("json.lock");
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    file.lock()?;
    Ok(file)
}

fn emit(resp: &AgentResponse, json_mode: bool) {
    if json_mode {
        println!(
            "{}",
            serde_json::to_string(resp).unwrap_or_else(|_| "{\"ok\":false}".into())
        );
    } else if resp.ok {
        println!(
            "{}",
            serde_json::to_string_pretty(&resp.data).unwrap_or_else(|_| "ok".into())
        );
    } else if let Some(err) = &resp.error {
        eprintln!("error [{}]: {}", err.code, err.message);
    }
}

fn print_help() {
    println!(
        "kastro {} — Agent-First streaming CLI\n\
         \n\
         Uso: kastro <comando> [subcomando] [opciones] [--json]\n\
         \n\
         Comandos principales:\n\
         \x20 status | schema | preflight | config show | devices list | logs tail\n\
         \x20 stream start|stop|resync | record start|stop\n\
         \x20 scene list|get|create|delete|rename|duplicate|set\n\
         \x20 transition set\n\
         \x20 source list|get|add|remove|rename|reorder|transform|crop|effects|props|patch\n\
         \x20 audio get|set | video set | output set | destinations list|add|set|remove\n\
         \x20 import-obs | --selftest\n\
         \n\
         Usa `kastro schema --json` para ver el contrato completo para agentes.",
        env!("CARGO_PKG_VERSION")
    );
}

fn usage(msg: impl Into<String>) -> AgentResponse {
    AgentResponse::err(EXIT_USAGE, "invalid_usage", msg, None)
}

fn parse_bool(s: &str) -> Result<bool, AgentResponse> {
    match s.to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Ok(true),
        "false" | "0" | "no" | "off" => Ok(false),
        _ => Err(usage(format!(
            "Valor booleano inválido '{s}' (usa true|false)."
        ))),
    }
}

fn parse_f32(s: &str, flag: &str) -> Result<f32, AgentResponse> {
    s.parse::<f32>()
        .map_err(|_| usage(format!("Número inválido para {flag}: '{s}'.")))
}

fn parse_u32(s: &str, flag: &str) -> Result<u32, AgentResponse> {
    s.parse::<u32>()
        .map_err(|_| usage(format!("Entero inválido para {flag}: '{s}'.")))
}

fn parse_u64(s: &str, flag: &str) -> Result<u64, AgentResponse> {
    s.parse::<u64>()
        .map_err(|_| usage(format!("Entero inválido para {flag}: '{s}'.")))
}

fn parse_hex(s: &str, flag: &str) -> Result<u32, AgentResponse> {
    let trimmed = s.trim().trim_start_matches('#');
    u32::from_str_radix(trimmed, 16)
        .map(|n| n & 0x00FF_FFFF)
        .map_err(|_| {
            usage(format!(
                "Color hexadecimal inválido para {flag}: '{s}' (ej. #FFFFFF)."
            ))
        })
}

fn parse_canvas(s: &str) -> Result<CanvasArg, AgentResponse> {
    match s.to_ascii_lowercase().as_str() {
        "main" | "horizontal" => Ok(CanvasArg::Main),
        "vertical" => Ok(CanvasArg::Vertical),
        _ => Err(usage(format!("Lienzo inválido '{s}' (usa main|vertical)."))),
    }
}

fn parse_mask(s: &str) -> Result<Mask, AgentResponse> {
    match s.to_ascii_lowercase().as_str() {
        "none" | "rect" | "rectangle" => Ok(Mask::None),
        "rounded" => Ok(Mask::Rounded),
        "circle" => Ok(Mask::Circle),
        _ => Err(usage(format!(
            "Máscara inválida '{s}' (usa none|rounded|circle)."
        ))),
    }
}

fn parse_preset(s: &str) -> Result<LayoutPreset, AgentResponse> {
    match s.to_ascii_lowercase().as_str() {
        "fit" => Ok(LayoutPreset::Fit),
        "fill" => Ok(LayoutPreset::Fill),
        "center" => Ok(LayoutPreset::Center),
        "pip_br" | "pip-br" => Ok(LayoutPreset::PipBr),
        "pip_bl" | "pip-bl" => Ok(LayoutPreset::PipBl),
        "pip_tr" | "pip-tr" => Ok(LayoutPreset::PipTr),
        "pip_tl" | "pip-tl" => Ok(LayoutPreset::PipTl),
        _ => Err(usage(format!(
            "Preset inválido '{s}' (usa fit|fill|center|pip_br|pip_bl|pip_tr|pip_tl)."
        ))),
    }
}

fn parse_platform(s: &str) -> Result<Platform, AgentResponse> {
    match s.to_ascii_lowercase().as_str() {
        "youtube" | "yt" => Ok(Platform::YouTube),
        "twitch" => Ok(Platform::Twitch),
        "kick" => Ok(Platform::Kick),
        "instagram" | "ig" => Ok(Platform::Instagram),
        "tiktok" => Ok(Platform::TikTok),
        "x" | "twitter" => Ok(Platform::X),
        "facebook" | "fb" => Ok(Platform::Facebook),
        "custom" | "rtmp" => Ok(Platform::Custom),
        _ => Err(usage(format!("Plataforma inválida '{s}'."))),
    }
}

fn parse_transition(s: &str) -> Result<TransitionKind, AgentResponse> {
    match s.to_ascii_lowercase().as_str() {
        "cut" | "corte" => Ok(TransitionKind::Cut),
        "fade" | "fundido" => Ok(TransitionKind::Fade),
        "fade_to_black" | "fade-to-black" => Ok(TransitionKind::FadeToBlack),
        _ => Err(usage(format!(
            "Transición inválida '{s}' (usa cut|fade|fade_to_black)."
        ))),
    }
}

fn next_val<'a>(args: &'a [String], i: &mut usize, flag: &str) -> Result<&'a str, AgentResponse> {
    *i += 1;
    args.get(*i)
        .map(String::as_str)
        .ok_or_else(|| usage(format!("Falta el valor para {flag}.")))
}

fn read_secret_from_stdin() -> Result<String, AgentResponse> {
    let mut buf = String::new();
    std::io::stdin()
        .read_to_string(&mut buf)
        .map_err(|e| AgentResponse::err(EXIT_ERR, "stdin_error", format!("{e}"), None))?;
    Ok(buf.trim().to_string())
}

pub fn parse_request(args: &[String]) -> Result<AgentRequest, AgentResponse> {
    let cmd = args
        .first()
        .map(String::as_str)
        .ok_or_else(|| usage("Falta un comando."))?;

    if args.iter().any(|a| a == "--key") {
        return Err(usage(
            "Por seguridad `--key` está prohibido en argumentos CLI. Usa `--key-env <VAR>` o `--key-stdin`.",
        ));
    }

    match cmd {
        "status" => Ok(AgentRequest::Status),
        "schema" => Ok(AgentRequest::Schema),
        "preflight" => Ok(AgentRequest::Preflight),
        "config" => match args.get(1).map(String::as_str) {
            None | Some("show") => Ok(AgentRequest::ConfigShow),
            Some(other) => Err(usage(format!("Subcomando config desconocido: '{other}'."))),
        },
        "devices" => match args.get(1).map(String::as_str) {
            None | Some("list") => Ok(AgentRequest::DevicesList),
            Some(other) => Err(usage(format!("Subcomando devices desconocido: '{other}'."))),
        },
        "logs" => {
            if args.get(1).map(String::as_str) != Some("tail") {
                return Err(usage("Usa `kastro logs tail [--lines N]`."));
            }
            let mut lines = 80usize;
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--lines" | "-n" => {
                        lines = parse_u32(next_val(args, &mut i, "--lines")?, "--lines")? as usize;
                    }
                    other => return Err(usage(format!("Flag desconocido: '{other}'."))),
                }
                i += 1;
            }
            Ok(AgentRequest::LogsTail { lines })
        }
        "stream" => match args.get(1).map(String::as_str) {
            Some("start") => {
                let confirm_preflight = args[2..].iter().any(|a| a == "--confirm-preflight");
                Ok(AgentRequest::StreamStart { confirm_preflight })
            }
            Some("stop") => Ok(AgentRequest::StreamStop),
            Some("resync") => Ok(AgentRequest::StreamResync),
            _ => Err(usage("Usa `kastro stream start|stop|resync`.")),
        },
        "record" => match args.get(1).map(String::as_str) {
            Some("start") => Ok(AgentRequest::RecordStart),
            Some("stop") => Ok(AgentRequest::RecordStop),
            _ => Err(usage("Usa `kastro record start|stop`.")),
        },
        "transition" => {
            if args.get(1).map(String::as_str) != Some("set") {
                return Err(usage(
                    "Usa `kastro transition set [--kind cut|fade|fade_to_black] [--duration-ms N]`.",
                ));
            }
            let mut kind = None;
            let mut duration_ms = None;
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--kind" => kind = Some(parse_transition(next_val(args, &mut i, "--kind")?)?),
                    "--duration-ms" => {
                        duration_ms = Some(parse_u32(
                            next_val(args, &mut i, "--duration-ms")?,
                            "--duration-ms",
                        )?);
                    }
                    other => return Err(usage(format!("Flag desconocido: '{other}'."))),
                }
                i += 1;
            }
            Ok(AgentRequest::TransitionSet { kind, duration_ms })
        }
        "scene" => parse_scene(&args[1..]),
        "source" => parse_source(&args[1..]),
        "audio" => parse_audio(&args[1..]),
        "video" => parse_video(&args[1..]),
        "output" => parse_output(&args[1..]),
        "destinations" | "dest" => parse_destinations(&args[1..]),
        other => Err(usage(format!("Comando desconocido: '{other}'."))),
    }
}

fn parse_scene(args: &[String]) -> Result<AgentRequest, AgentResponse> {
    match args.first().map(String::as_str) {
        Some("list") => Ok(AgentRequest::SceneList),
        Some("get") => Ok(AgentRequest::SceneGet {
            scene: args
                .get(1)
                .cloned()
                .ok_or_else(|| usage("Usa `kastro scene get <id|name>`."))?,
        }),
        Some("create") => {
            let name = args
                .get(1)
                .cloned()
                .ok_or_else(|| usage("Usa `kastro scene create <name> [--activate]`."))?;
            let activate = args[2..].iter().any(|a| a == "--activate");
            Ok(AgentRequest::SceneCreate { name, activate })
        }
        Some("delete") => Ok(AgentRequest::SceneDelete {
            scene: args
                .get(1)
                .cloned()
                .ok_or_else(|| usage("Usa `kastro scene delete <id|name>`."))?,
        }),
        Some("rename") => {
            let scene = args
                .get(1)
                .cloned()
                .ok_or_else(|| usage("Usa `kastro scene rename <id|name> <new-name>`."))?;
            let name = args
                .get(2)
                .cloned()
                .ok_or_else(|| usage("Usa `kastro scene rename <id|name> <new-name>`."))?;
            Ok(AgentRequest::SceneRename { scene, name })
        }
        Some("duplicate") => {
            let scene = args.get(1).cloned().ok_or_else(|| {
                usage("Usa `kastro scene duplicate <id|name> [new-name] [--activate]`.")
            })?;
            let activate = args[2..].iter().any(|a| a == "--activate");
            let name = args[2..].iter().find(|a| !a.starts_with('-')).cloned();
            Ok(AgentRequest::SceneDuplicate {
                scene,
                name,
                activate,
            })
        }
        Some("set") => Ok(AgentRequest::SceneSet {
            scene: args
                .get(1)
                .cloned()
                .ok_or_else(|| usage("Usa `kastro scene set <id|name>`."))?,
        }),
        _ => Err(usage(
            "Usa `kastro scene list|get|create|delete|rename|duplicate|set`.",
        )),
    }
}

fn parse_source(args: &[String]) -> Result<AgentRequest, AgentResponse> {
    let sub = args
        .first()
        .map(String::as_str)
        .ok_or_else(|| usage("Falta subcomando de source."))?;

    match sub {
        "list" => {
            let mut scene = None;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--scene" => scene = Some(next_val(args, &mut i, "--scene")?.to_string()),
                    other => return Err(usage(format!("Flag desconocido: '{other}'."))),
                }
                i += 1;
            }
            Ok(AgentRequest::SourceList { scene })
        }
        "get" => {
            let source = args
                .get(1)
                .cloned()
                .ok_or_else(|| usage("Usa `kastro source get <id|name> [--scene S]`."))?;
            let mut scene = None;
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--scene" => scene = Some(next_val(args, &mut i, "--scene")?.to_string()),
                    other => return Err(usage(format!("Flag desconocido: '{other}'."))),
                }
                i += 1;
            }
            Ok(AgentRequest::SourceGet { scene, source })
        }
        "add" => {
            let kind = args
                .get(1)
                .cloned()
                .ok_or_else(|| usage("Usa `kastro source add <kind> [--name N] ...`."))?;
            let mut scene = None;
            let mut name = None;
            let mut params = Map::new();
            let mut i = 2;
            while i < args.len() {
                let flag = args[i].as_str();
                match flag {
                    "--scene" => scene = Some(next_val(args, &mut i, flag)?.to_string()),
                    "--name" => name = Some(next_val(args, &mut i, flag)?.to_string()),
                    "--text" => {
                        params.insert(
                            "text".into(),
                            Value::String(next_val(args, &mut i, flag)?.into()),
                        );
                    }
                    "--size" => {
                        params.insert(
                            "size".into(),
                            json!(parse_f32(next_val(args, &mut i, flag)?, flag)?),
                        );
                    }
                    "--rgb" => {
                        params.insert(
                            "rgb".into(),
                            json!(parse_hex(next_val(args, &mut i, flag)?, flag)?),
                        );
                    }
                    "--url" => {
                        params.insert(
                            "url".into(),
                            Value::String(next_val(args, &mut i, flag)?.into()),
                        );
                    }
                    "--css" => {
                        params.insert(
                            "css".into(),
                            Value::String(next_val(args, &mut i, flag)?.into()),
                        );
                    }
                    "--width" | "--browser-width" => {
                        params.insert(
                            "browser_width".into(),
                            json!(parse_u32(next_val(args, &mut i, flag)?, flag)?),
                        );
                    }
                    "--height" | "--browser-height" => {
                        params.insert(
                            "browser_height".into(),
                            json!(parse_u32(next_val(args, &mut i, flag)?, flag)?),
                        );
                    }
                    "--fps" => {
                        params.insert(
                            "fps".into(),
                            json!(parse_u32(next_val(args, &mut i, flag)?, flag)?),
                        );
                    }
                    "--adaptive-fps" => {
                        params.insert(
                            "adaptive_fps".into(),
                            json!(parse_bool(next_val(args, &mut i, flag)?)?),
                        );
                    }
                    "--path" => {
                        params.insert(
                            "path".into(),
                            Value::String(next_val(args, &mut i, flag)?.into()),
                        );
                    }
                    "--looping" => {
                        params.insert(
                            "looping".into(),
                            json!(parse_bool(next_val(args, &mut i, flag)?)?),
                        );
                    }
                    "--muted" => {
                        params.insert(
                            "muted".into(),
                            json!(parse_bool(next_val(args, &mut i, flag)?)?),
                        );
                    }
                    "--device-id" => {
                        params.insert(
                            "device_id".into(),
                            Value::String(next_val(args, &mut i, flag)?.into()),
                        );
                    }
                    "--display-id" => {
                        params.insert(
                            "display_id".into(),
                            json!(parse_u32(next_val(args, &mut i, flag)?, flag)?),
                        );
                    }
                    "--show-cursor" => {
                        params.insert(
                            "show_cursor".into(),
                            json!(parse_bool(next_val(args, &mut i, flag)?)?),
                        );
                    }
                    "--window-id" => {
                        params.insert(
                            "window_id".into(),
                            json!(parse_u32(next_val(args, &mut i, flag)?, flag)?),
                        );
                    }
                    "--title" => {
                        params.insert(
                            "title".into(),
                            Value::String(next_val(args, &mut i, flag)?.into()),
                        );
                    }
                    "--duration-secs" => {
                        params.insert(
                            "duration_secs".into(),
                            json!(parse_u64(next_val(args, &mut i, flag)?, flag)?),
                        );
                    }
                    "--x" => {
                        params.insert(
                            "x".into(),
                            json!(parse_f32(next_val(args, &mut i, flag)?, flag)?),
                        );
                    }
                    "--y" => {
                        params.insert(
                            "y".into(),
                            json!(parse_f32(next_val(args, &mut i, flag)?, flag)?),
                        );
                    }
                    "--w" => {
                        params.insert(
                            "w".into(),
                            json!(parse_f32(next_val(args, &mut i, flag)?, flag)?),
                        );
                    }
                    "--h" => {
                        params.insert(
                            "h".into(),
                            json!(parse_f32(next_val(args, &mut i, flag)?, flag)?),
                        );
                    }
                    "--visible" => {
                        params.insert(
                            "visible".into(),
                            json!(parse_bool(next_val(args, &mut i, flag)?)?),
                        );
                    }
                    "--opacity" => {
                        params.insert(
                            "opacity".into(),
                            json!(parse_f32(next_val(args, &mut i, flag)?, flag)?),
                        );
                    }
                    other => return Err(usage(format!("Flag desconocido: '{other}'."))),
                }
                i += 1;
            }
            Ok(AgentRequest::SourceAdd {
                scene,
                name,
                kind,
                params: Value::Object(params),
            })
        }
        "remove" => {
            let source = args
                .get(1)
                .cloned()
                .ok_or_else(|| usage("Usa `kastro source remove <id|name> [--scene S]`."))?;
            let mut scene = None;
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--scene" => scene = Some(next_val(args, &mut i, "--scene")?.to_string()),
                    other => return Err(usage(format!("Flag desconocido: '{other}'."))),
                }
                i += 1;
            }
            Ok(AgentRequest::SourceRemove { scene, source })
        }
        "rename" => {
            let source = args.get(1).cloned().ok_or_else(|| {
                usage("Usa `kastro source rename <id|name> <new-name> [--scene S]`.")
            })?;
            let name = args.get(2).cloned().ok_or_else(|| {
                usage("Usa `kastro source rename <id|name> <new-name> [--scene S]`.")
            })?;
            let mut scene = None;
            let mut i = 3;
            while i < args.len() {
                match args[i].as_str() {
                    "--scene" => scene = Some(next_val(args, &mut i, "--scene")?.to_string()),
                    other => return Err(usage(format!("Flag desconocido: '{other}'."))),
                }
                i += 1;
            }
            Ok(AgentRequest::SourceRename {
                scene,
                source,
                name,
            })
        }
        "reorder" => {
            let source = args.get(1).cloned().ok_or_else(|| {
                usage("Usa `kastro source reorder <id|name> (--index N|--front|--back|--onto S)`.")
            })?;
            let mut scene = None;
            let mut index = None;
            let mut to_front = false;
            let mut to_back = false;
            let mut onto = None;
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--scene" => scene = Some(next_val(args, &mut i, "--scene")?.to_string()),
                    "--index" => {
                        index = Some(
                            parse_u32(next_val(args, &mut i, "--index")?, "--index")? as usize
                        );
                    }
                    "--front" => to_front = true,
                    "--back" => to_back = true,
                    "--onto" => onto = Some(next_val(args, &mut i, "--onto")?.to_string()),
                    other => return Err(usage(format!("Flag desconocido: '{other}'."))),
                }
                i += 1;
            }
            Ok(AgentRequest::SourceReorder {
                scene,
                source,
                index,
                to_front,
                to_back,
                onto,
            })
        }
        "transform" => {
            let source = args.get(1).cloned().ok_or_else(|| {
                usage("Usa `kastro source transform <id|name> [--x F --y F --w F --h F ...]`.")
            })?;
            let mut scene = None;
            let mut canvas = CanvasArg::Main;
            let mut x = None;
            let mut y = None;
            let mut w = None;
            let mut h = None;
            let mut opacity = None;
            let mut visible = None;
            let mut locked = None;
            let mut preset = None;
            let mut i = 2;
            while i < args.len() {
                let flag = args[i].as_str();
                match flag {
                    "--scene" => scene = Some(next_val(args, &mut i, flag)?.to_string()),
                    "--canvas" => canvas = parse_canvas(next_val(args, &mut i, flag)?)?,
                    "--x" => x = Some(parse_f32(next_val(args, &mut i, flag)?, flag)?),
                    "--y" => y = Some(parse_f32(next_val(args, &mut i, flag)?, flag)?),
                    "--w" => w = Some(parse_f32(next_val(args, &mut i, flag)?, flag)?),
                    "--h" => h = Some(parse_f32(next_val(args, &mut i, flag)?, flag)?),
                    "--opacity" => opacity = Some(parse_f32(next_val(args, &mut i, flag)?, flag)?),
                    "--visible" => visible = Some(parse_bool(next_val(args, &mut i, flag)?)?),
                    "--locked" => locked = Some(parse_bool(next_val(args, &mut i, flag)?)?),
                    "--preset" => preset = Some(parse_preset(next_val(args, &mut i, flag)?)?),
                    other => return Err(usage(format!("Flag desconocido: '{other}'."))),
                }
                i += 1;
            }
            Ok(AgentRequest::SourceTransform {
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
            })
        }
        "crop" => {
            let source = args
                .get(1)
                .cloned()
                .ok_or_else(|| usage("Usa `kastro source crop <id|name> [--left F --top F --right F --bottom F|--reset]`."))?;
            let mut scene = None;
            let mut canvas = CanvasArg::Main;
            let mut left = None;
            let mut top = None;
            let mut right = None;
            let mut bottom = None;
            let mut reset = false;
            let mut i = 2;
            while i < args.len() {
                let flag = args[i].as_str();
                match flag {
                    "--scene" => scene = Some(next_val(args, &mut i, flag)?.to_string()),
                    "--canvas" => canvas = parse_canvas(next_val(args, &mut i, flag)?)?,
                    "--left" => left = Some(parse_f32(next_val(args, &mut i, flag)?, flag)?),
                    "--top" => top = Some(parse_f32(next_val(args, &mut i, flag)?, flag)?),
                    "--right" => right = Some(parse_f32(next_val(args, &mut i, flag)?, flag)?),
                    "--bottom" => bottom = Some(parse_f32(next_val(args, &mut i, flag)?, flag)?),
                    "--reset" => reset = true,
                    other => return Err(usage(format!("Flag desconocido: '{other}'."))),
                }
                i += 1;
            }
            Ok(AgentRequest::SourceCrop {
                scene,
                source,
                canvas,
                left,
                top,
                right,
                bottom,
                reset,
            })
        }
        "effects" => {
            let source = args.get(1).cloned().ok_or_else(|| {
                usage("Usa `kastro source effects <id|name> [--mask ... --shadow ... --reset]`.")
            })?;
            let mut scene = None;
            let mut mask = None;
            let mut radius = None;
            let mut border_width = None;
            let mut border_rgb = None;
            let mut shadow = None;
            let mut remove_background = None;
            let mut fast_cutout = None;
            let mut reset = false;
            let mut i = 2;
            while i < args.len() {
                let flag = args[i].as_str();
                match flag {
                    "--scene" => scene = Some(next_val(args, &mut i, flag)?.to_string()),
                    "--mask" => mask = Some(parse_mask(next_val(args, &mut i, flag)?)?),
                    "--radius" => radius = Some(parse_f32(next_val(args, &mut i, flag)?, flag)?),
                    "--border-width" => {
                        border_width = Some(parse_f32(next_val(args, &mut i, flag)?, flag)?);
                    }
                    "--border-rgb" => {
                        border_rgb = Some(parse_hex(next_val(args, &mut i, flag)?, flag)?);
                    }
                    "--shadow" => shadow = Some(parse_bool(next_val(args, &mut i, flag)?)?),
                    "--remove-background" => {
                        remove_background = Some(parse_bool(next_val(args, &mut i, flag)?)?);
                    }
                    "--fast-cutout" => {
                        fast_cutout = Some(parse_bool(next_val(args, &mut i, flag)?)?);
                    }
                    "--reset" => reset = true,
                    other => return Err(usage(format!("Flag desconocido: '{other}'."))),
                }
                i += 1;
            }
            Ok(AgentRequest::SourceEffects {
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
            })
        }
        "props" => {
            let source = args
                .get(1)
                .cloned()
                .ok_or_else(|| usage("Usa `kastro source props <id|name> [flags]`."))?;
            let mut scene = None;
            let mut params = Map::new();
            let mut i = 2;
            while i < args.len() {
                let flag = args[i].as_str();
                match flag {
                    "--scene" => scene = Some(next_val(args, &mut i, flag)?.to_string()),
                    "--text" => {
                        params.insert(
                            "text".into(),
                            Value::String(next_val(args, &mut i, flag)?.into()),
                        );
                    }
                    "--size" => {
                        params.insert(
                            "size".into(),
                            json!(parse_f32(next_val(args, &mut i, flag)?, flag)?),
                        );
                    }
                    "--rgb" => {
                        params.insert(
                            "rgb".into(),
                            json!(parse_hex(next_val(args, &mut i, flag)?, flag)?),
                        );
                    }
                    "--url" => {
                        params.insert(
                            "url".into(),
                            Value::String(next_val(args, &mut i, flag)?.into()),
                        );
                    }
                    "--css" => {
                        params.insert(
                            "css".into(),
                            Value::String(next_val(args, &mut i, flag)?.into()),
                        );
                    }
                    "--browser-width" | "--width" => {
                        params.insert(
                            "browser_width".into(),
                            json!(parse_u32(next_val(args, &mut i, flag)?, flag)?),
                        );
                    }
                    "--browser-height" | "--height" => {
                        params.insert(
                            "browser_height".into(),
                            json!(parse_u32(next_val(args, &mut i, flag)?, flag)?),
                        );
                    }
                    "--fps" => {
                        params.insert(
                            "fps".into(),
                            json!(parse_u32(next_val(args, &mut i, flag)?, flag)?),
                        );
                    }
                    "--adaptive-fps" => {
                        params.insert(
                            "adaptive_fps".into(),
                            json!(parse_bool(next_val(args, &mut i, flag)?)?),
                        );
                    }
                    "--path" => {
                        params.insert(
                            "path".into(),
                            Value::String(next_val(args, &mut i, flag)?.into()),
                        );
                    }
                    "--looping" => {
                        params.insert(
                            "looping".into(),
                            json!(parse_bool(next_val(args, &mut i, flag)?)?),
                        );
                    }
                    "--muted" => {
                        params.insert(
                            "muted".into(),
                            json!(parse_bool(next_val(args, &mut i, flag)?)?),
                        );
                    }
                    "--device-id" => {
                        params.insert(
                            "device_id".into(),
                            Value::String(next_val(args, &mut i, flag)?.into()),
                        );
                    }
                    "--display-id" => {
                        params.insert(
                            "display_id".into(),
                            json!(parse_u32(next_val(args, &mut i, flag)?, flag)?),
                        );
                    }
                    "--show-cursor" => {
                        params.insert(
                            "show_cursor".into(),
                            json!(parse_bool(next_val(args, &mut i, flag)?)?),
                        );
                    }
                    "--window-id" => {
                        params.insert(
                            "window_id".into(),
                            json!(parse_u32(next_val(args, &mut i, flag)?, flag)?),
                        );
                    }
                    "--title" => {
                        params.insert(
                            "title".into(),
                            Value::String(next_val(args, &mut i, flag)?.into()),
                        );
                    }
                    "--duration-secs" => {
                        params.insert(
                            "duration_secs".into(),
                            json!(parse_u64(next_val(args, &mut i, flag)?, flag)?),
                        );
                    }
                    "--countdown" => {
                        params.insert(
                            "countdown".into(),
                            Value::String(next_val(args, &mut i, flag)?.into()),
                        );
                    }
                    "--auto-start" => {
                        params.insert(
                            "auto_start".into(),
                            json!(parse_bool(next_val(args, &mut i, flag)?)?),
                        );
                    }
                    "--auto-reset" => {
                        params.insert(
                            "auto_reset".into(),
                            json!(parse_bool(next_val(args, &mut i, flag)?)?),
                        );
                    }
                    other => return Err(usage(format!("Flag desconocido: '{other}'."))),
                }
                i += 1;
            }
            Ok(AgentRequest::SourceProps {
                scene,
                source,
                params: Value::Object(params),
            })
        }
        "patch" => {
            let source = args.get(1).cloned().ok_or_else(|| {
                usage("Usa `kastro source patch <id|name> --patch-json '<json>'`.")
            })?;
            let mut scene = None;
            let mut patch_str = None;
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--scene" => scene = Some(next_val(args, &mut i, "--scene")?.to_string()),
                    "--patch-json" => {
                        patch_str = Some(next_val(args, &mut i, "--patch-json")?.to_string());
                    }
                    other => return Err(usage(format!("Flag desconocido: '{other}'."))),
                }
                i += 1;
            }
            let raw = patch_str.ok_or_else(|| usage("Falta `--patch-json '<json>'`."))?;
            let patch: Value = serde_json::from_str(&raw)
                .map_err(|e| usage(format!("JSON inválido en --patch-json: {e}")))?;
            Ok(AgentRequest::SourcePatch {
                scene,
                source,
                patch,
            })
        }
        other => Err(usage(format!("Subcomando source desconocido: '{other}'."))),
    }
}

fn parse_audio(args: &[String]) -> Result<AgentRequest, AgentResponse> {
    match args.first().map(String::as_str) {
        None | Some("get") => Ok(AgentRequest::AudioGet),
        Some("set") => {
            let mut mic_enabled = None;
            let mut mic_device = None;
            let mut mic_volume = None;
            let mut mic_muted = None;
            let mut voice_processing = None;
            let mut system_enabled = None;
            let mut system_volume = None;
            let mut system_muted = None;
            let mut i = 1;
            while i < args.len() {
                let flag = args[i].as_str();
                match flag {
                    "--mic-enabled" => {
                        mic_enabled = Some(parse_bool(next_val(args, &mut i, flag)?)?)
                    }
                    "--mic-device" => {
                        let v = next_val(args, &mut i, flag)?;
                        mic_device = Some(if v.eq_ignore_ascii_case("default") || v.is_empty() {
                            None
                        } else {
                            Some(v.to_string())
                        });
                    }
                    "--mic-volume" => {
                        mic_volume = Some(parse_f32(next_val(args, &mut i, flag)?, flag)?)
                    }
                    "--mic-muted" => mic_muted = Some(parse_bool(next_val(args, &mut i, flag)?)?),
                    "--voice-processing" => {
                        voice_processing = Some(parse_bool(next_val(args, &mut i, flag)?)?);
                    }
                    "--system-enabled" => {
                        system_enabled = Some(parse_bool(next_val(args, &mut i, flag)?)?);
                    }
                    "--system-volume" => {
                        system_volume = Some(parse_f32(next_val(args, &mut i, flag)?, flag)?);
                    }
                    "--system-muted" => {
                        system_muted = Some(parse_bool(next_val(args, &mut i, flag)?)?);
                    }
                    other => return Err(usage(format!("Flag desconocido: '{other}'."))),
                }
                i += 1;
            }
            Ok(AgentRequest::AudioSet {
                mic_enabled,
                mic_device,
                mic_volume,
                mic_muted,
                voice_processing,
                system_enabled,
                system_volume,
                system_muted,
            })
        }
        Some(other) => Err(usage(format!("Subcomando audio desconocido: '{other}'."))),
    }
}

fn parse_video(args: &[String]) -> Result<AgentRequest, AgentResponse> {
    if args.first().map(String::as_str) != Some("set") {
        return Err(usage(
            "Usa `kastro video set [--width N --height N --fps N ...]`.",
        ));
    }
    let mut width = None;
    let mut height = None;
    let mut fps = None;
    let mut eco_preview = None;
    let mut vertical_enabled = None;
    let mut vertical_width = None;
    let mut vertical_height = None;
    let mut vertical_bitrate_kbps = None;
    let mut i = 1;
    while i < args.len() {
        let flag = args[i].as_str();
        match flag {
            "--width" => width = Some(parse_u32(next_val(args, &mut i, flag)?, flag)?),
            "--height" => height = Some(parse_u32(next_val(args, &mut i, flag)?, flag)?),
            "--fps" => fps = Some(parse_u32(next_val(args, &mut i, flag)?, flag)?),
            "--eco-preview" => eco_preview = Some(parse_bool(next_val(args, &mut i, flag)?)?),
            "--vertical-enabled" => {
                vertical_enabled = Some(parse_bool(next_val(args, &mut i, flag)?)?);
            }
            "--vertical-width" => {
                vertical_width = Some(parse_u32(next_val(args, &mut i, flag)?, flag)?);
            }
            "--vertical-height" => {
                vertical_height = Some(parse_u32(next_val(args, &mut i, flag)?, flag)?);
            }
            "--vertical-bitrate-kbps" => {
                vertical_bitrate_kbps = Some(parse_u32(next_val(args, &mut i, flag)?, flag)?);
            }
            other => return Err(usage(format!("Flag desconocido: '{other}'."))),
        }
        i += 1;
    }
    Ok(AgentRequest::VideoSet {
        width,
        height,
        fps,
        eco_preview,
        vertical_enabled,
        vertical_width,
        vertical_height,
        vertical_bitrate_kbps,
    })
}

fn parse_output(args: &[String]) -> Result<AgentRequest, AgentResponse> {
    if args.first().map(String::as_str) != Some("set") {
        return Err(usage(
            "Usa `kastro output set [--video-bitrate-kbps N ...]`.",
        ));
    }
    let mut video_bitrate_kbps = None;
    let mut audio_bitrate_kbps = None;
    let mut keyframe_interval_sec = None;
    let mut record_dir = None;
    let mut auto_reconnect = None;
    let mut dynamic_bitrate = None;
    let mut i = 1;
    while i < args.len() {
        let flag = args[i].as_str();
        match flag {
            "--video-bitrate-kbps" => {
                video_bitrate_kbps = Some(parse_u32(next_val(args, &mut i, flag)?, flag)?);
            }
            "--audio-bitrate-kbps" => {
                audio_bitrate_kbps = Some(parse_u32(next_val(args, &mut i, flag)?, flag)?);
            }
            "--keyframe-interval-sec" => {
                keyframe_interval_sec = Some(parse_u32(next_val(args, &mut i, flag)?, flag)?);
            }
            "--record-dir" => record_dir = Some(next_val(args, &mut i, flag)?.to_string()),
            "--auto-reconnect" => {
                auto_reconnect = Some(parse_bool(next_val(args, &mut i, flag)?)?);
            }
            "--dynamic-bitrate" => {
                dynamic_bitrate = Some(parse_bool(next_val(args, &mut i, flag)?)?);
            }
            other => return Err(usage(format!("Flag desconocido: '{other}'."))),
        }
        i += 1;
    }
    Ok(AgentRequest::OutputSet {
        video_bitrate_kbps,
        audio_bitrate_kbps,
        keyframe_interval_sec,
        record_dir,
        auto_reconnect,
        dynamic_bitrate,
    })
}

fn parse_destinations(args: &[String]) -> Result<AgentRequest, AgentResponse> {
    match args.first().map(String::as_str) {
        None | Some("list") => Ok(AgentRequest::DestinationsList),
        Some("add") => {
            let platform = parse_platform(
                args.get(1)
                    .map(String::as_str)
                    .ok_or_else(|| usage("Usa `kastro destinations add <platform> [flags]`."))?,
            )?;
            let mut name = None;
            let mut server = None;
            let mut canvas = None;
            let mut enabled = None;
            let mut key = None;
            let mut i = 2;
            while i < args.len() {
                let flag = args[i].as_str();
                match flag {
                    "--name" => name = Some(next_val(args, &mut i, flag)?.to_string()),
                    "--server" => server = Some(next_val(args, &mut i, flag)?.to_string()),
                    "--canvas" => canvas = Some(parse_canvas(next_val(args, &mut i, flag)?)?),
                    "--enabled" => enabled = Some(parse_bool(next_val(args, &mut i, flag)?)?),
                    "--key-env" => {
                        let var = next_val(args, &mut i, flag)?;
                        key = Some(std::env::var(var).map_err(|_| {
                            usage(format!("Variable de entorno '{var}' no definida."))
                        })?);
                    }
                    "--key-stdin" => key = Some(read_secret_from_stdin()?),
                    other => return Err(usage(format!("Flag desconocido: '{other}'."))),
                }
                i += 1;
            }
            Ok(AgentRequest::DestinationAdd {
                platform,
                name,
                server,
                canvas,
                enabled,
                key,
            })
        }
        Some("set") => {
            let dest = args
                .get(1)
                .cloned()
                .ok_or_else(|| usage("Usa `kastro destinations set <id|name> [flags]`."))?;
            let mut enabled = None;
            let mut name = None;
            let mut server = None;
            let mut canvas = None;
            let mut bandwidth_test = None;
            let mut key = None;
            let mut i = 2;
            while i < args.len() {
                let flag = args[i].as_str();
                match flag {
                    "--enabled" => enabled = Some(parse_bool(next_val(args, &mut i, flag)?)?),
                    "--name" => name = Some(next_val(args, &mut i, flag)?.to_string()),
                    "--server" => server = Some(next_val(args, &mut i, flag)?.to_string()),
                    "--canvas" => canvas = Some(parse_canvas(next_val(args, &mut i, flag)?)?),
                    "--bandwidth-test" => {
                        bandwidth_test = Some(parse_bool(next_val(args, &mut i, flag)?)?);
                    }
                    "--key-env" => {
                        let var = next_val(args, &mut i, flag)?;
                        key = Some(std::env::var(var).map_err(|_| {
                            usage(format!("Variable de entorno '{var}' no definida."))
                        })?);
                    }
                    "--key-stdin" => key = Some(read_secret_from_stdin()?),
                    other => return Err(usage(format!("Flag desconocido: '{other}'."))),
                }
                i += 1;
            }
            Ok(AgentRequest::DestinationSet {
                dest,
                enabled,
                name,
                server,
                canvas,
                bandwidth_test,
                key,
            })
        }
        Some("remove") => Ok(AgentRequest::DestinationRemove {
            dest: args
                .get(1)
                .cloned()
                .ok_or_else(|| usage("Usa `kastro destinations remove <id|name>`."))?,
        }),
        Some(other) => Err(usage(format!(
            "Subcomando destinations desconocido: '{other}'."
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_plaintext_key_flag() {
        let args: Vec<String> = ["destinations", "add", "twitch", "--key", "secret"]
            .into_iter()
            .map(String::from)
            .collect();
        let err = parse_request(&args).unwrap_err();
        assert_eq!(err.exit_code, EXIT_USAGE);
    }

    #[test]
    fn unknown_commands_fail_instead_of_opening_the_gui() {
        let run = |args: &[&str]| {
            let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
            (is_cli_invocation(&args), try_run(&args))
        };
        assert_eq!(run(&["kastro", "nope"]), (true, Some(EXIT_USAGE)));
        assert_eq!(
            run(&["kastro", "--nope", "--json"]),
            (true, Some(EXIT_USAGE))
        );
        assert_eq!(run(&["kastro"]), (false, None));
        assert_eq!(run(&["kastro", "--settings=2"]), (false, None));
        assert_eq!(run(&["kastro", "--selftest"]), (true, None));
    }

    #[test]
    fn parses_canvas_transform_with_preset() {
        let args: Vec<String> = [
            "source",
            "transform",
            "Camera",
            "--canvas",
            "vertical",
            "--preset",
            "pip_br",
            "--opacity",
            "0.9",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let req = parse_request(&args).unwrap();
        assert!(matches!(
            req,
            AgentRequest::SourceTransform {
                canvas: CanvasArg::Vertical,
                preset: Some(LayoutPreset::PipBr),
                ..
            }
        ));
    }
}
