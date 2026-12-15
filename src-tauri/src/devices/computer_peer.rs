use super::computer::{power_command, ComputerAction, ComputerOs, PowerResult};
use crate::config;
use http_body_util::Full;
use hyper::{
    body::{Bytes, Incoming},
    header::{AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE},
    server::conn::http1,
    service::service_fn,
    Method, Request, Response, StatusCode,
};
use hyper_util::rt::TokioIo;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    convert::Infallible,
    fs,
    io::Write,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::Path,
    sync::Arc,
    time::Duration,
};
use subtle::ConstantTimeEq;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tokio::{
    net::TcpListener,
    process::Command,
    sync::{Mutex, Semaphore},
    task::{JoinHandle, JoinSet},
    time::timeout,
};

const PORT: u16 = 47921;
const SUPPORTED: bool = cfg!(any(
    target_os = "linux",
    target_os = "macos",
    target_os = "windows"
));

fn os() -> ComputerOs {
    if cfg!(target_os = "windows") {
        ComputerOs::Windows
    } else if cfg!(target_os = "macos") {
        ComputerOs::Macos
    } else {
        ComputerOs::Linux
    }
}

pub(crate) fn pairing_key(token: &str) -> Result<[u8; 32], String> {
    let mut bytes = [0; 32];
    hex::decode_to_slice(token, &mut bytes).map_err(|_| {
        "Paste the 64-character API token from the target Frog instance".to_string()
    })?;
    Ok(bytes)
}

#[derive(Default)]
pub(crate) struct Receiver(Mutex<ReceiverState>);

#[derive(Default)]
struct ReceiverState {
    running: Option<Running>,
    startup_error: Option<String>,
}

struct Running {
    task: JoinHandle<()>,
    #[cfg(target_os = "windows")]
    token: String,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[derive(Serialize)]
pub(crate) struct ReceiverView {
    supported: bool,
    running: bool,
    enabled: bool,
    port: u16,
    addresses: Vec<Ipv4Addr>,
    error: Option<String>,
}

impl ReceiverState {
    fn is_running(&self) -> bool {
        self.running
            .as_ref()
            .is_some_and(|server| !server.task.is_finished())
    }

    async fn view(&self, path: &Path) -> Result<ReceiverView, String> {
        let token = read_token(path)?;
        let running = self.is_running() || externally_running(token.as_deref()).await;
        let addresses = if running {
            interfaces()
                .filter(|interface| !interface.ip.is_loopback())
                .map(|interface| interface.ip)
                .collect()
        } else {
            Vec::new()
        };
        Ok(ReceiverView {
            supported: SUPPORTED,
            enabled: token.is_some(),
            running,
            port: PORT,
            addresses,
            error: if running {
                None
            } else {
                self.startup_error.clone()
            },
        })
    }
}

fn interfaces() -> impl Iterator<Item = if_addrs::Ifv4Addr> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|interface| match interface.addr {
            if_addrs::IfAddr::V4(address) => Some(address),
            _ => None,
        })
}

fn on_local_subnet(source: SocketAddr, local: SocketAddr) -> bool {
    let (IpAddr::V4(source), IpAddr::V4(local)) = (source.ip(), local.ip()) else {
        return false;
    };
    if source.is_loopback() {
        return local.is_loopback();
    }
    interfaces().any(|interface| {
        let mask = u32::from(interface.netmask);
        interface.ip == local
            && mask != 0
            && (u32::from(source) & mask) == (u32::from(local) & mask)
    })
}

pub(crate) fn token_path(app: &AppHandle) -> Result<std::path::PathBuf, String> {
    Ok(config::path(app)?.with_file_name("computer-api-token"))
}

fn save_token(path: &Path, token: &str) -> Result<(), String> {
    let directory = path.parent().ok_or("Missing app data directory")?;
    let mut file = tempfile::NamedTempFile::new_in(directory).map_err(|error| error.to_string())?;
    file.write_all(token.as_bytes())
        .map_err(|error| error.to_string())?;
    file.persist(path).map_err(|error| error.to_string())?;
    Ok(())
}

fn read_token(path: &Path) -> Result<Option<String>, String> {
    match fs::read_to_string(path) {
        Ok(token) => Ok(Some(token)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

fn receiver_proof(nonce: &[u8; 32], token: &[u8; 32]) -> [u8; 32] {
    // The local ownership probe uses a fixed-size nonce and secret, and never sends the bearer token.
    let mut hash = Sha256::new();
    hash.update(b"Frog local receiver status v1");
    hash.update(nonce);
    hash.update(token);
    hash.finalize().into()
}

#[cfg(target_os = "windows")]
async fn externally_running(token: Option<&str>) -> bool {
    let Some(token) = token.and_then(|token| pairing_key(token).ok()) else {
        return false;
    };
    let mut nonce = [0; 32];
    if getrandom::fill(&mut nonce).is_err() {
        return false;
    }
    let Ok(client) = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(1))
        .build()
    else {
        return false;
    };
    let Ok(response) = client
        .get(format!("http://127.0.0.1:{PORT}/v1/status"))
        .header("x-frog-receiver-nonce", hex::encode(nonce))
        .send()
        .await
    else {
        return false;
    };
    response.status().is_success()
        && response
            .headers()
            .get("x-frog-receiver-proof")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| pairing_key(value).ok())
            .is_some_and(|proof| bool::from(proof.ct_eq(&receiver_proof(&nonce, &token))))
}

#[cfg(not(target_os = "windows"))]
async fn externally_running(_token: Option<&str>) -> bool {
    false
}

pub(crate) async fn start_saved(app: AppHandle) {
    if !SUPPORTED {
        return;
    }
    let receiver = app.state::<Receiver>();
    let mut state = receiver.0.lock().await;
    if state.is_running() {
        return;
    }
    let result = async {
        let Some(token) = read_token(&token_path(&app)?)? else {
            return Ok(None);
        };
        if externally_running(Some(&token)).await {
            return Ok(None);
        }
        let listener = bind().await?;
        start(listener, token).map(Some)
    }
    .await;
    match result {
        Ok(running) => {
            state.running = running;
            state.startup_error = None;
        }
        Err(error) => state.startup_error = Some(error),
    }
}

async fn bind() -> Result<TcpListener, String> {
    TcpListener::bind((Ipv4Addr::UNSPECIFIED, PORT))
        .await
        .map_err(|error| format!("Could not start the LAN API on port {PORT}: {error}"))
}

#[cfg(target_os = "windows")]
pub(crate) async fn run_background(path: std::path::PathBuf) {
    let mut running: Option<Running> = None;
    let mut interval = tokio::time::interval(Duration::from_secs(1));
    loop {
        interval.tick().await;
        let token = read_token(&path).ok().flatten();
        if running.as_ref().is_some_and(|server| {
            server.task.is_finished() || token.as_deref() != Some(server.token.as_str())
        }) {
            if let Some(mut server) = running.take() {
                server.task.abort();
                let _ = (&mut server.task).await;
            }
        }
        if running.is_none() {
            if let Some(token) = token {
                if let Ok(listener) = bind().await {
                    running = start(listener, token).ok();
                }
            }
        }
    }
}

fn start(listener: TcpListener, token: String) -> Result<Running, String> {
    let secret = pairing_key(&token)?;
    let task = tokio::spawn(serve(listener, secret, Arc::new(Semaphore::new(1))));
    Ok(Running {
        task,
        #[cfg(target_os = "windows")]
        token,
    })
}

#[tauri::command]
pub(crate) async fn computer_api_status(
    app: AppHandle,
    receiver: State<'_, Receiver>,
) -> Result<ReceiverView, String> {
    let state = receiver.0.lock().await;
    state.view(&token_path(&app)?).await
}

#[tauri::command]
pub(crate) async fn set_computer_api(
    app: AppHandle,
    receiver: State<'_, Receiver>,
    enabled: bool,
) -> Result<ReceiverView, String> {
    if !SUPPORTED {
        return Err("The computer power API is available on desktop Frog".into());
    }
    let mut state = receiver.0.lock().await;
    let path = token_path(&app)?;
    if enabled {
        let persisted = read_token(&path)?;
        if !state.is_running() && !externally_running(persisted.as_deref()).await {
            let listener = bind().await?;
            let token = match persisted {
                Some(token) => token,
                None => {
                    let mut secret = [0; 32];
                    getrandom::fill(&mut secret)
                        .map_err(|error| format!("Could not generate an API token: {error}"))?;
                    let token = hex::encode(secret);
                    save_token(&path, &token)?;
                    token
                }
            };
            state.running = Some(start(listener, token)?);
        }
    } else {
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string()),
        }
        if let Some(mut running) = state.running.take() {
            running.task.abort();
            let _ = (&mut running.task).await;
        }
    }
    state.startup_error = None;
    state.view(&path).await
}

#[tauri::command]
pub(crate) fn copy_computer_api_token(app: AppHandle) -> Result<(), String> {
    let token =
        read_token(&token_path(&app)?)?.ok_or("Enable the LAN API before copying its token")?;
    app.clipboard()
        .write_text(token)
        .map_err(|error| error.to_string())
}

async fn serve(listener: TcpListener, token: [u8; 32], power: Arc<Semaphore>) {
    const MAX_CONNECTIONS: usize = 16;
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            result = listener.accept(), if connections.len() < MAX_CONNECTIONS => {
                let Ok((stream, source)) = result else { break };
                let Ok(local) = stream.local_addr() else { continue };
                if !on_local_subnet(source, local) {
                    continue;
                }
                let power = Arc::clone(&power);
                connections.spawn(async move {
                    let service = service_fn(|request| {
                        let power = Arc::clone(&power);
                        async move { Ok::<_, Infallible>(handle_request(request, &token, &power, source.ip().is_loopback()).await) }
                    });
                    let mut http = http1::Builder::new();
                    http.keep_alive(false);
                    let _ = timeout(Duration::from_secs(17), http.serve_connection(TokioIo::new(stream), service)).await;
                });
            }
            _ = connections.join_next(), if !connections.is_empty() => {}
        }
    }
}

#[derive(Deserialize, Serialize)]
struct ApiReply {
    os: ComputerOs,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<PowerResult>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

fn reply(
    status: StatusCode,
    result: Option<PowerResult>,
    error: Option<String>,
) -> Response<Full<Bytes>> {
    let value = ApiReply {
        os: os(),
        result,
        error,
    };
    let body = serde_json::to_string(&value).expect("serializing a power reply");
    Response::builder()
        .status(status)
        .header(CONTENT_TYPE, "application/json")
        .header(CACHE_CONTROL, "no-store")
        .body(Full::new(Bytes::from(body)))
        .expect("static response headers")
}

fn error(status: StatusCode, message: impl Into<String>) -> Response<Full<Bytes>> {
    reply(status, None, Some(message.into()))
}

fn authorized(token: &[u8; 32], header: Option<&hyper::header::HeaderValue>) -> bool {
    header
        .and_then(|header| header.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .and_then(|value| pairing_key(value).ok())
        .is_some_and(|provided| bool::from(token.ct_eq(&provided)))
}

async fn handle_request(
    request: Request<Incoming>,
    token: &[u8; 32],
    power: &Semaphore,
    is_loopback: bool,
) -> Response<Full<Bytes>> {
    if is_loopback && request.method() == Method::GET && request.uri().path() == "/v1/status" {
        if let Some(nonce) = request
            .headers()
            .get("x-frog-receiver-nonce")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| pairing_key(value).ok())
        {
            let mut response = Response::new(Full::new(Bytes::new()));
            response.headers_mut().insert(
                "x-frog-receiver-proof",
                hyper::header::HeaderValue::from_str(&hex::encode(receiver_proof(&nonce, token)))
                    .expect("hex proof is an ASCII header"),
            );
            return response;
        }
    }
    if !authorized(token, request.headers().get(AUTHORIZATION)) {
        return error(StatusCode::UNAUTHORIZED, "A valid bearer token is required");
    }
    let action = match (request.method(), request.uri().path()) {
        (&Method::GET, "/v1/status") => return reply(StatusCode::OK, None, None),
        (&Method::POST, "/v1/power/sleep") => ComputerAction::Sleep,
        (&Method::POST, "/v1/power/restart") => ComputerAction::Restart,
        (&Method::POST, "/v1/power/shutdown") => ComputerAction::Shutdown,
        _ => return error(StatusCode::NOT_FOUND, "Unknown API route or method"),
    };
    let Ok(_permit) = power.try_acquire() else {
        return error(StatusCode::CONFLICT, "A power command is already running");
    };
    match local_power(action).await {
        Ok(result) => reply(StatusCode::OK, Some(result), None),
        Err(message) => error(StatusCode::INTERNAL_SERVER_ERROR, message),
    }
}

async fn local_power(action: ComputerAction) -> Result<PowerResult, String> {
    // All words are fixed executable names, literal arguments, or encoded PowerShell.
    let command = power_command(os(), action).ok_or("Wake requires a separate LAN sender")?;
    let mut words = command.split_ascii_whitespace();
    let mut process = Command::new(words.next().ok_or("Missing power command")?);
    #[cfg(target_os = "windows")]
    process.creation_flags(0x08000000); // CREATE_NO_WINDOW
    process.args(words).kill_on_drop(true);
    let output = match timeout(Duration::from_secs(12), process.output()).await {
        Ok(output) => output.map_err(|error| format!("Could not run power command: {error}"))?,
        Err(_) => return Ok(PowerResult::Unconfirmed),
    };
    if output.status.success() {
        return Ok(PowerResult::Accepted);
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let detail = stderr.trim();
    Err(if detail.is_empty() {
        format!("Power command failed ({})", output.status)
    } else {
        detail.chars().take(400).collect()
    })
}

pub(crate) async fn request(
    host: &str,
    port: u16,
    token: &str,
    expected_os: ComputerOs,
    action: Option<ComputerAction>,
) -> Result<PowerResult, String> {
    let action_path = match action {
        None => "",
        Some(ComputerAction::Sleep) => "sleep",
        Some(ComputerAction::Restart) => "restart",
        Some(ComputerAction::Shutdown) => "shutdown",
        Some(ComputerAction::Wake) => return Err("Wake requires a separate LAN sender".into()),
    };
    let base = format!("http://{host}:{port}/v1");
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|error| error.to_string())?;
    let status = send(client.get(format!("{base}/status")), token).await?;
    if status.os != expected_os {
        return Err("The Frog receiver reported a different operating system".into());
    }
    if action_path.is_empty() {
        return Ok(PowerResult::Accepted);
    }
    let request = client.post(format!("{base}/power/{action_path}"));
    // A successful power action can interrupt the connection before its response.
    let response = match request.bearer_auth(token).send().await {
        Ok(response) => response,
        Err(error) if error.is_connect() => {
            return Err(format!("Could not connect to Frog: {error}"))
        }
        Err(_) => return Ok(PowerResult::Unconfirmed),
    };
    decode(response)
        .await?
        .result
        .ok_or_else(|| "Frog returned no power result".into())
}

async fn send(request: reqwest::RequestBuilder, token: &str) -> Result<ApiReply, String> {
    let response = request
        .bearer_auth(token)
        .send()
        .await
        .map_err(|error| format!("Could not connect to the target Frog instance: {error}"))?;
    decode(response).await
}

async fn decode(response: reqwest::Response) -> Result<ApiReply, String> {
    let status = response.status();
    let reply: ApiReply = response
        .json()
        .await
        .map_err(|_| format!("Invalid response from Frog ({status})"))?;
    if status.is_success() {
        Ok(reply)
    } else {
        Err(reply
            .error
            .unwrap_or_else(|| format!("Frog request failed ({status})")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn lan_api_checks_token_method_route_and_power_lock() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let secret = [0x4a; 32];
        let token = hex::encode(secret);
        let power = Arc::new(Semaphore::new(1));
        let _prevent_power_action = power.acquire().await.unwrap();
        let server = tokio::spawn(serve(listener, secret, Arc::clone(&power)));

        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let base = format!("http://127.0.0.1:{port}/v1");
        assert_eq!(
            client
                .get(format!("{base}/status"))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            client
                .post(format!("{base}/power/shutdown"))
                .bearer_auth(hex::encode([0x4b; 32]))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        assert!(request("127.0.0.1", port, &token, os(), None).await.is_ok());
        let nonce = [0x11; 32];
        let probe = client
            .get(format!("{base}/status"))
            .header("x-frog-receiver-nonce", hex::encode(nonce))
            .send()
            .await
            .unwrap();
        assert_eq!(
            probe
                .headers()
                .get("x-frog-receiver-proof")
                .unwrap()
                .to_str()
                .unwrap(),
            hex::encode(receiver_proof(&nonce, &secret))
        );
        assert_ne!(
            receiver_proof(&nonce, &secret),
            receiver_proof(&[0x12; 32], &secret)
        );

        assert_eq!(
            client
                .get(format!("{base}/power/shutdown"))
                .bearer_auth(&token)
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            request("127.0.0.1", port, &token, os(), Some(ComputerAction::Sleep))
                .await
                .err()
                .as_deref(),
            Some("A power command is already running")
        );
        server.abort();
    }
}
