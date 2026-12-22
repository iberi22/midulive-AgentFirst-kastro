//! IPC local autenticado entre la CLI y la instancia viva de Kastro.
//!
//! Usa un socket loopback (`127.0.0.1:0`) con framing NDJSON y un token
//! aleatorio de 256 bits por sesión guardado en `agent.endpoint.json` junto a
//! `config.json`. Cero `unsafe`, cero crates externos, idéntico en Windows y macOS.

use super::AgentResponse;
use super::service::AgentRequest;
use crate::config::Config;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

#[derive(Clone, Debug, Serialize, Deserialize)]
struct EndpointInfo {
    pid: u32,
    port: u16,
    token: String,
}

#[derive(Serialize, Deserialize)]
struct WireRequest {
    token: String,
    request: AgentRequest,
}

pub struct AgentJob {
    pub request: AgentRequest,
    pub reply: mpsc::SyncSender<AgentResponse>,
}

/// Servidor IPC que vive dentro de la instancia dueña (GUI).
/// Al hacer `Drop`, limpia el archivo `agent.endpoint.json`.
pub struct AgentServer {
    endpoint_path: PathBuf,
}

impl Drop for AgentServer {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.endpoint_path);
    }
}

pub fn endpoint_path() -> PathBuf {
    Config::path()
        .parent()
        .map(|p| p.join("agent.endpoint.json"))
        .unwrap_or_else(|| PathBuf::from("agent.endpoint.json"))
}

fn generate_token() -> String {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("system RNG failed");
    let mut hex = String::with_capacity(64);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

fn write_endpoint(path: &PathBuf, info: &EndpointInfo) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let data = serde_json::to_vec_pretty(info)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, &data)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

impl AgentServer {
    /// Arranca el listener local y devuelve el receptor asíncrono para GPUI.
    pub fn start() -> std::io::Result<(Self, async_channel::Receiver<AgentJob>)> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let token = generate_token();
        let path = endpoint_path();
        let info = EndpointInfo {
            pid: std::process::id(),
            port,
            token: token.clone(),
        };
        write_endpoint(&path, &info)?;

        let (tx, rx) = async_channel::unbounded::<AgentJob>();
        std::thread::Builder::new()
            .name("kastro-agent-ipc".into())
            .spawn(move || {
                for incoming in listener.incoming() {
                    let Ok(stream) = incoming else {
                        continue;
                    };
                    let tx = tx.clone();
                    let expected_token = token.clone();
                    std::thread::spawn(move || {
                        handle_connection(stream, &expected_token, &tx);
                    });
                }
            })?;

        log::info!("Agent IPC listo en 127.0.0.1:{port}");
        Ok((
            Self {
                endpoint_path: path,
            },
            rx,
        ))
    }
}

fn handle_connection(
    mut stream: TcpStream,
    expected_token: &str,
    tx: &async_channel::Sender<AgentJob>,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    let mut line = String::new();
    let read_ok = {
        let mut reader = BufReader::new(&stream);
        reader.read_line(&mut line).is_ok()
    };
    if !read_ok || line.trim().is_empty() {
        return;
    }

    let response = match serde_json::from_str::<WireRequest>(line.trim()) {
        Ok(wire) if wire.token == expected_token => {
            let (reply_tx, reply_rx) = mpsc::sync_channel(1);
            let job = AgentJob {
                request: wire.request,
                reply: reply_tx,
            };
            if tx.send_blocking(job).is_err() {
                AgentResponse::err(
                    super::EXIT_OWNER,
                    "owner_closing",
                    "Kastro está cerrando y no puede procesar la orden.",
                    None,
                )
            } else {
                match reply_rx.recv_timeout(Duration::from_secs(10)) {
                    Ok(resp) => resp,
                    Err(_) => AgentResponse::err(
                        super::EXIT_ERR,
                        "ipc_timeout",
                        "Tiempo de espera agotado esperando respuesta de la instancia activa.",
                        None,
                    ),
                }
            }
        }
        Ok(_) => AgentResponse::err(
            super::EXIT_OWNER,
            "unauthorized",
            "Token de sesión IPC inválido.",
            None,
        ),
        Err(e) => AgentResponse::err(
            super::EXIT_USAGE,
            "invalid_request",
            format!("Petición IPC inválida: {e}"),
            None,
        ),
    };

    if let Ok(mut encoded) = serde_json::to_vec(&response) {
        encoded.push(b'\n');
        let _ = stream.write_all(&encoded);
        let _ = stream.flush();
    }
}

/// Intenta enviar una orden a la instancia viva de Kastro.
/// Devuelve `None` si no hay ninguna instancia abierta o el archivo de endpoint es obsoleto.
/// Una vez conectado ya no: si se pierde la respuesta, la orden pudo ejecutarse, y
/// repetirla sin conexión editaría `config.json` por detrás de la GUI.
pub fn try_send_to_live(request: &AgentRequest) -> Option<AgentResponse> {
    let path = endpoint_path();
    let raw = std::fs::read_to_string(&path).ok()?;
    let info: EndpointInfo = serde_json::from_str(&raw).ok()?;
    let addr = SocketAddr::from(([127, 0, 0, 1], info.port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(1200)).ok()?;
    Some(exchange(&mut stream, info.token, request).unwrap_or_else(|e| {
        AgentResponse::err(
            super::EXIT_ERR,
            "ipc_no_reply",
            format!(
                "Kastro está abierto pero no respondió ({e}). Comprueba con `kastro status` si la orden se aplicó."
            ),
            None,
        )
    }))
}

fn exchange(
    stream: &mut TcpStream,
    token: String,
    request: &AgentRequest,
) -> std::io::Result<AgentResponse> {
    stream.set_read_timeout(Some(Duration::from_secs(12)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let wire = WireRequest {
        token,
        request: request.clone(),
    };
    let mut payload = serde_json::to_vec(&wire)?;
    payload.push(b'\n');
    stream.write_all(&payload)?;
    stream.flush()?;

    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line)?;
    Ok(serde_json::from_str(line.trim())?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lost_reply_is_an_error_not_an_offline_edit() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let server = std::thread::spawn(move || {
            let (peer, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(peer).read_line(&mut line).unwrap();
            line
        });
        assert!(exchange(&mut stream, "t".into(), &AgentRequest::Status).is_err());
        assert!(server.join().unwrap().contains("status"));
    }
}
