use super::{
    battery::Source,
    client::{http_client, PeerClient, Reply},
    credentials::{decode_key, random_key, Credentials},
    internal, operations, peer_for, relay, settings_path, ApiError, ApiResult, Controller,
    PeerInfo, PORT,
};
use crate::config;
use http_body_util::{BodyExt, Full, Limited};
use hyper::{
    body::{Bytes, Incoming},
    header::{AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_MATCH},
    server::conn::http1,
    service::service_fn,
    Method, Request, Response, StatusCode,
};
use hyper_util::rt::TokioIo;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    convert::Infallible,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::Duration,
};
use subtle::ConstantTimeEq;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::TcpListener,
    sync::{Mutex, Semaphore},
    task::JoinSet,
    time::{sleep, timeout},
};
use uuid::Uuid;

const OWNER_NONCE: &str = "x-frog-owner-nonce";
const OWNER_PROOF: &str = "x-frog-owner-proof";
const CONFIG_LIMIT: usize = 2 * 1024 * 1024;

#[derive(Default)]
pub(crate) struct ApiState(Mutex<Option<String>>, OnceLock<Arc<Controller>>);

pub(super) fn app_controller(app: &AppHandle) -> Result<Arc<Controller>, String> {
    let state = app.state::<ApiState>();
    let path = config::path(app)?;
    Ok(state
        .1
        .get_or_init(|| controller(path, Some(app.clone()), false))
        .clone())
}

#[derive(Serialize)]
pub(crate) struct ApiStatus {
    running: bool,
    port: u16,
    addresses: Vec<Ipv4Addr>,
    peer_id: Option<Uuid>,
    error: Option<String>,
}

#[tauri::command]
pub(crate) async fn api_status(app: AppHandle) -> Result<ApiStatus, String> {
    let mut status = ApiStatus {
        running: false,
        port: PORT,
        addresses: Vec::new(),
        peer_id: None,
        error: None,
    };
    let path = settings_path(&config::path(&app)?);
    let credentials = Credentials::initialize(&path)?;
    status.running = owns_listener(&credentials, PORT).await;
    status.peer_id = Some(credentials.id);
    if status.running {
        status.addresses = interfaces()
            .map(|address| address.ip)
            .filter(|ip| !ip.is_loopback())
            .collect();
        status.addresses.sort_unstable();
        status.addresses.dedup();
    } else {
        status.error = app.state::<ApiState>().0.lock().await.clone();
    }
    Ok(status)
}

#[tauri::command]
pub(crate) fn copy_api_token(app: AppHandle) -> Result<(), String> {
    let path = settings_path(&config::path(&app)?);
    let token = Credentials::initialize(&path)?.token()?;
    app.clipboard()
        .write_text(token)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub(crate) fn rotate_api_token(app: AppHandle) -> Result<(), String> {
    Credentials::rotate(&settings_path(&config::path(&app)?))
}

#[tauri::command]
pub(crate) async fn relay_status(app: AppHandle) -> Result<relay::Status, String> {
    let path = config::path(&app)?;
    let credentials = Credentials::initialize(&settings_path(&path))?;
    relay::status(&path, &credentials).await
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum ControlTarget {
    DeviceControls,
    FrogPeer { device_id: String },
    Workflow { executor: Option<Uuid> },
}

#[derive(Serialize)]
pub(crate) struct ControlPath {
    name: String,
    route: Option<super::client::Route>,
}

#[tauri::command]
pub(crate) async fn device_control_path(
    app: AppHandle,
    target: ControlTarget,
) -> Result<Option<ControlPath>, String> {
    use crate::config::DeviceSettings;

    let path = config::path(&app)?;
    let local = Credentials::initialize(&settings_path(&path))?.id;
    let config = config::read_file_if_present(&path)?.unwrap_or_default();
    let (id, selected, route) = match target {
        ControlTarget::DeviceControls => {
            let Some(executor) = super::configured_executor(&config, local).await else {
                return Ok(None);
            };
            (Some(executor.id), None, executor.route)
        }
        ControlTarget::Workflow { executor } => (executor, None, None),
        ControlTarget::FrogPeer { device_id } => {
            let device = config.device(&device_id)?;
            let DeviceSettings::Frog(peer) = &device.settings else { return Ok(None) };
            (peer.peer_id, Some(device), None)
        }
    };
    let selected = match (id, selected) {
        (Some(id), _) if id == local => return Ok(None),
        (_, Some(device)) => Some(device),
        (Some(id), None) => config.devices.iter().find(|device| {
            matches!(&device.settings, DeviceSettings::Frog(peer) if peer.peer_id == Some(id))
        }),
        (None, None) => return Ok(None),
    };
    let Some(device) = selected else {
        return Ok(Some(ControlPath { name: "Controller".into(), route: None }));
    };
    let DeviceSettings::Frog(peer) = &device.settings else { return Ok(None) };
    let route = match route {
        Some(route) => Some(route),
        None => match PeerClient::new(peer) {
            Ok(peer) => peer.route().await.ok(),
            Err(_) => None,
        },
    };
    Ok(Some(ControlPath { name: device.name.clone(), route }))
}

#[tauri::command]
pub(crate) fn save_relay_settings(app: AppHandle, settings: relay::Settings) -> Result<(), String> {
    settings.save(&config::path(&app)?)
}

pub(crate) fn local_identity(config_path: &Path) -> Result<(Uuid, String), String> {
    let credentials = Credentials::initialize(&settings_path(config_path))?;
    Ok((credentials.id, credentials.token()?))
}

pub(crate) async fn start(app: AppHandle) {
    match app_controller(&app) {
        Ok(controller) => {
            let state = app.state::<ApiState>();
            #[cfg(target_os = "windows")]
            let _foreground = match foreground_marker(&controller.config_path).and_then(|file| {
                fs2::FileExt::try_lock_exclusive(&file)?;
                Ok(file)
            }) {
                Ok(file) => file,
                Err(error) => {
                    *state.0.lock().await = Some(format!("Could not claim the Frog API: {error}"));
                    return;
                }
            };
            tokio::join!(
                run_loop(controller.clone(), PORT, Some(&state)),
                relay::supervise(controller.clone()),
                super::sync::run(controller)
            );
        }
        Err(error) => *app.state::<ApiState>().0.lock().await = Some(error),
    }
}

#[cfg(target_os = "windows")]
pub(crate) async fn run_background(config_path: PathBuf) {
    let Ok(marker) = foreground_marker(&config_path) else {
        return;
    };
    let controller = controller(config_path, None, false);
    loop {
        loop {
            if fs2::FileExt::try_lock_shared(&marker).is_ok() {
                let _ = fs2::FileExt::unlock(&marker);
                break;
            }
            sleep(Duration::from_millis(500)).await;
        }
        tokio::select! {
            _ = async {
                tokio::join!(run_loop(controller.clone(), PORT, None), relay::supervise(controller.clone()), super::sync::run(controller.clone()));
            } => {}
            _ = async {
                loop {
                    sleep(Duration::from_millis(250)).await;
                    if fs2::FileExt::try_lock_shared(&marker).is_err() {
                        break;
                    }
                    let _ = fs2::FileExt::unlock(&marker);
                }
            } => {}
        }
    }
}

#[cfg(target_os = "windows")]
fn foreground_marker(config_path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(config_path.with_file_name("frog-foreground.lock"))
}

pub(crate) async fn run_headless(data: PathBuf) -> Result<(), String> {
    std::fs::create_dir_all(&data).map_err(|e| e.to_string())?;
    let controller = controller(data.join("frog.toml"), None, true);
    let path = settings_path(&controller.config_path);
    let credentials = Credentials::initialize(&path)?;
    let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, PORT))
        .await
        .map_err(|e| e.to_string())?;
    eprintln!(
        "Frog listening on {PORT}, relay peer ID {}",
        credentials.relay_key().public().to_peer_id()
    );
    tokio::join!(
        serve(listener, path, controller.clone()),
        relay::supervise(controller.clone()),
        super::sync::run(controller)
    );
    Ok(())
}

fn controller(config_path: PathBuf, app: Option<AppHandle>, headless: bool) -> Arc<Controller> {
    Arc::new(Controller {
        config_path,
        power: Arc::new(Semaphore::new(1)),
        battery: app.as_ref().map(Source::for_app).unwrap_or_default(),
        media: app
            .as_ref()
            .map(|app| {
                app.state::<Arc<crate::devices::gate_media::Media>>()
                    .inner()
                    .clone()
            })
            .unwrap_or_default(),
        app,
        headless,
    })
}

#[cfg(test)]
async fn run(config_path: PathBuf, port: u16, state: Option<&ApiState>, app: Option<AppHandle>) {
    run_loop(controller(config_path, app, false), port, state).await;
}

async fn run_loop(controller: Arc<Controller>, port: u16, state: Option<&ApiState>) {
    let path = settings_path(&controller.config_path);
    loop {
        let result = async {
            let credentials = Credentials::initialize(&path)?;
            match TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)).await {
                Ok(listener) => Ok(Some(listener)),
                Err(_) if owns_listener(&credentials, port).await => Ok(None),
                Err(error) => Err(format!(
                    "Could not start the Frog API on port {port}: {error}"
                )),
            }
        }
        .await;
        match result {
            Ok(listener) => {
                if let Some(state) = state {
                    *state.0.lock().await = None;
                }
                if let Some(listener) = listener {
                    serve(listener, path.clone(), Arc::clone(&controller)).await;
                }
            }
            Err(error) => {
                if let Some(state) = state {
                    *state.0.lock().await = Some(error);
                }
            }
        }
        sleep(Duration::from_secs(1)).await;
    }
}

async fn owns_listener(credentials: &Credentials, port: u16) -> bool {
    let (Ok(nonce), Ok(client)) = (random_key(), http_client(Duration::from_secs(1))) else {
        return false;
    };
    let response = client
        .get(format!("http://127.0.0.1:{port}/v1/peer"))
        .header(OWNER_NONCE, hex::encode(nonce))
        .send()
        .await;
    response
        .ok()
        .filter(|response| response.status().is_success())
        .and_then(|response| decode_key(response.headers().get(OWNER_PROOF)?.to_str().ok()?))
        .is_some_and(|proof| bool::from(proof.ct_eq(&credentials.proof(&nonce))))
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

async fn serve(listener: TcpListener, path: PathBuf, controller: Arc<Controller>) {
    const MAX_CONNECTIONS: usize = 16;
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            result = listener.accept(), if connections.len() < MAX_CONNECTIONS => {
                let Ok((stream, source)) = result else { break };
                let Ok(local) = stream.local_addr() else { continue };
                let local_api = if controller.headless { source.ip().is_loopback() } else { on_local_subnet(source, local) };
                let controller = Arc::clone(&controller);
                let path = path.clone();
                connections.spawn(async move {
                    let service = service_fn(|request: Request<Incoming>| async {
                        let mut response = if request.uri().path() == relay::PATH {
                            relay::upgrade(request).await.unwrap_or_else(|| json_response(
                                StatusCode::NOT_FOUND, json!({"error": "Frog relay is unavailable"}),
                            ))
                        } else if local_api {
                            respond(&controller, &path, request, source.ip().is_loopback()).await
                        } else {
                            json_response(StatusCode::NOT_FOUND, json!({"error": "Use the Frog relay"}))
                        };
                        if response.status() != StatusCode::SWITCHING_PROTOCOLS {
                            response.headers_mut().insert(hyper::header::CONNECTION, hyper::header::HeaderValue::from_static("close"));
                        }
                        Ok::<_, Infallible>(response)
                    });
                    let http = http1::Builder::new();
                    let _ = timeout(Duration::from_secs(100), http.serve_connection(TokioIo::new(stream), service).with_upgrades()).await;
                });
            }
            _ = connections.join_next(), if !connections.is_empty() => {}
        }
    }
}

pub(super) async fn serve_stream(
    stream: impl AsyncRead + AsyncWrite + Unpin,
    controller: Arc<Controller>,
    loopback: bool,
) {
    let path = settings_path(&controller.config_path);
    let service = service_fn(|request| async {
        Ok::<_, Infallible>(respond(&controller, &path, request, loopback).await)
    });
    let mut http = http1::Builder::new();
    http.keep_alive(false);
    let _ = timeout(
        Duration::from_secs(100),
        http.serve_connection(TokioIo::new(stream), service),
    )
    .await;
}

async fn respond(
    controller: &Controller,
    path: &Path,
    request: Request<Incoming>,
    loopback: bool,
) -> Response<Full<Bytes>> {
    let credentials = Credentials::read(path).map_err(internal);
    let result = match credentials {
        Ok(credentials) => {
            if loopback && request.method() == Method::GET && request.uri().path() == "/v1/peer" {
                if let Some(nonce) = request
                    .headers()
                    .get(OWNER_NONCE)
                    .and_then(|value| decode_key(value.to_str().ok()?))
                {
                    return Response::builder()
                        .header(OWNER_PROOF, hex::encode(credentials.proof(&nonce)))
                        .header(CACHE_CONTROL, "no-store")
                        .body(Full::new(Bytes::new()))
                        .expect("valid owner proof");
                }
            }
            dispatch(controller, &credentials, request).await
        }
        Err(error) => Err(error),
    };
    match result {
        Ok(response) => response,
        Err(ApiError(status, message)) => json_response(status, json!({ "error": message })),
    }
}

fn json_response(status: StatusCode, value: Value) -> Response<Full<Bytes>> {
    Response::builder()
        .status(status)
        .header(CONTENT_TYPE, "application/json")
        .header(CACHE_CONTROL, "no-store")
        .body(Full::new(Bytes::from(value.to_string())))
        .expect("valid Frog API response")
}

fn config_etag(source: &str) -> String {
    format!("\"{}\"", hex::encode(Sha256::digest(source.as_bytes())))
}

async fn config_response(
    controller: &Controller,
    request: Request<Incoming>,
) -> ApiResult<Response<Full<Bytes>>> {
    let path = controller.config_path.clone();
    match *request.method() {
        Method::POST if request.headers().get(CONTENT_TYPE)
            .is_some_and(|value| value == super::sync::CONTENT_TYPE) => {
            let bytes = bounded_body(request, config::sync::LIMIT + 16, "Configuration sync").await?;
            let reply = super::sync::receive(controller, bytes).await?;
            Ok(Response::builder()
                .header(CACHE_CONTROL, "no-store")
                .header(CONTENT_TYPE, super::sync::CONTENT_TYPE)
                .body(Full::new(Bytes::from(reply)))
                .expect("valid Frog sync response"))
        }
        Method::GET => {
            let source = tokio::task::spawn_blocking(move || config::export_file(&path))
                .await
                .map_err(internal)?
                .map_err(internal)?;
            Ok(Response::builder()
                .header(ETAG, config_etag(&source))
                .header(CACHE_CONTROL, "no-store")
                .header(CONTENT_TYPE, "application/toml")
                .body(Full::new(Bytes::from(source)))
                .expect("valid Frog TOML response"))
        }
        Method::PUT => {
            let expected = request
                .headers()
                .get_all(IF_MATCH)
                .iter()
                .map(|value| value.to_str().map(str::to_owned))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| ApiError(StatusCode::BAD_REQUEST, "Invalid If-Match header".into()))?;
            let bytes = bounded_body(request, CONFIG_LIMIT, "Configuration").await?;
            let app = controller.app.clone();
            let media = Arc::clone(&controller.media);
            tokio::task::spawn_blocking(move || {
                let source = std::str::from_utf8(&bytes).map_err(|_| {
                    ApiError(
                        StatusCode::BAD_REQUEST,
                        "Frog configuration must be UTF-8 TOML".into(),
                    )
                })?;
                let imported = config::parse(source)
                    .map_err(|error| ApiError(StatusCode::BAD_REQUEST, error))?;
                let condition = |current: &str| {
                    let etag = config_etag(current);
                    expected
                        .iter()
                        .flat_map(|value| value.split(','))
                        .map(str::trim)
                        .any(|tag| tag == "*" || tag == etag)
                };
                let check = (!expected.is_empty()).then_some(&condition as &dyn Fn(&str) -> bool);
                if !config::replace_file(&path, &imported, check).map_err(internal)? {
                    return Err(ApiError(
                        StatusCode::PRECONDITION_FAILED,
                        "The Frog configuration changed. Fetch it again before saving.".into(),
                    ));
                }
                if let Some(app) = app {
                    config::refresh_after_replacement(&app);
                    let _ = app.emit("frog-config-replaced", ());
                } else {
                    media.clear();
                }
                Ok(Response::builder()
                    .status(StatusCode::NO_CONTENT)
                    .header(CACHE_CONTROL, "no-store")
                    .body(Full::new(Bytes::new()))
                    .expect("valid empty response"))
            })
            .await
            .map_err(internal)?
        }
        _ => Err(ApiError(
            StatusCode::NOT_FOUND,
            "Unknown Frog API route or method".into(),
        )),
    }
}

async fn bounded_body(request: Request<Incoming>, limit: usize, name: &str) -> ApiResult<Bytes> {
    timeout(
        Duration::from_secs(15),
        Limited::new(request.into_body(), limit).collect(),
    )
    .await
    .map_err(|_| {
        ApiError(
            StatusCode::REQUEST_TIMEOUT,
            format!("{name} body did not arrive in time"),
        )
    })?
    .map_err(|error| {
        if error.is::<http_body_util::LengthLimitError>() {
            ApiError(
                StatusCode::PAYLOAD_TOO_LARGE,
                format!("{name} body exceeds {limit} bytes"),
            )
        } else {
            ApiError(
                StatusCode::BAD_REQUEST,
                format!("Could not read {name} body"),
            )
        }
    })
    .map(|body| body.to_bytes())
}

async fn dispatch(
    controller: &Controller,
    credentials: &Credentials,
    request: Request<Incoming>,
) -> ApiResult<Response<Full<Bytes>>> {
    let headers = request.headers().get_all(AUTHORIZATION);
    let mut headers = headers.iter();
    let authorized = headers
        .next()
        .filter(|_| headers.next().is_none())
        .and_then(|header| header.to_str().ok())
        .is_some_and(|header| credentials.authorize(header));
    if !authorized {
        return Err(ApiError(
            StatusCode::UNAUTHORIZED,
            "A valid Frog API bearer token is required".into(),
        ));
    }
    let path = request.uri().path();
    let incoming = if let Some(target) = request.headers().get("x-frog-executor") {
        if target.to_str().ok().and_then(|id| Uuid::parse_str(id).ok()) != Some(credentials.id) {
            return Err(ApiError(
                StatusCode::CONFLICT,
                "The request reached a different Frog".into(),
            ));
        }
        true
    } else {
        false
    };
    if path == "/v1/operations" && request.method() == Method::POST {
        let body = bounded_body(request, 128 * 1024, "Operation").await?;
        let call: operations::Call = serde_json::from_slice(&body).map_err(|_| {
            ApiError(
                StatusCode::BAD_REQUEST,
                "Invalid Frog operation or arguments".into(),
            )
        })?;
        return operations::route(controller, credentials.id, call, incoming)
            .await
            .map(|result| json_response(StatusCode::OK, result));
    }
    if let Some(rest) = path.strip_prefix("/v1/peers/") {
        let (peer, suffix) = rest.split_once('/').ok_or_else(|| {
            ApiError(
                StatusCode::NOT_FOUND,
                "Expected a peer ID and Frog API resource".into(),
            )
        })?;
        let peer = Uuid::parse_str(peer)
            .map_err(|_| ApiError(StatusCode::BAD_REQUEST, "Invalid peer ID".into()))?;
        let mut target = format!("/v1/{suffix}");
        if let Some(query) = request.uri().query() {
            target.push('?');
            target.push_str(query);
        }
        return forward(
            controller,
            request,
            &target,
            peer.into(),
            incoming || peer == credentials.id,
        )
        .await;
    }
    if let Some(ticket) = path.strip_prefix("/v1/media/") {
        let mut media = Request::builder()
            .method(request.method())
            .uri(format!("/{ticket}"))
            .body(Vec::new())
            .map_err(internal)?;
        if let Some(range) = request.headers().get(hyper::header::RANGE) {
            media
                .headers_mut()
                .insert(hyper::header::RANGE, range.clone());
        }
        return Ok(crate::devices::gate_media::serve(&controller.media, media)
            .await
            .map(|body| Full::new(Bytes::from(body))));
    }
    if path == "/v1/config" {
        return config_response(controller, request).await;
    }
    if path == "/v1/relay/settings" {
        return match *request.method() {
            Method::GET => {
                let status = relay::status(&controller.config_path, credentials)
                    .await
                    .map_err(internal)?;
                Ok(json_response(StatusCode::OK, json!(status)))
            }
            Method::PUT => {
                let body = bounded_body(request, 8192, "Relay settings").await?;
                let settings: relay::Settings = serde_json::from_slice(&body).map_err(|_| {
                    ApiError(
                        StatusCode::BAD_REQUEST,
                        "Invalid Frog relay settings".into(),
                    )
                })?;
                settings
                    .save(&controller.config_path)
                    .map_err(|e| ApiError(StatusCode::BAD_REQUEST, e))?;
                Ok(json_response(
                    StatusCode::OK,
                    json!(relay::status(&controller.config_path, credentials)
                        .await
                        .map_err(internal)?),
                ))
            }
            _ => Err(ApiError(
                StatusCode::NOT_FOUND,
                "Unknown Frog API route or method".into(),
            )),
        };
    }
    let route = path.split('/').collect::<Vec<_>>();
    if let (false, ["", "v1", "devices", id, "state" | "actions"]) = (incoming, route.as_slice()) {
        let config = controller.settings()?;
        if let Some(executor) = Controller::device_target(&config, id, credentials.id).await? {
            let resource = request.uri().path().to_owned();
            return forward(controller, request, &resource, executor, false).await;
        }
    }
    match (request.method(), route.as_slice()) {
        (&Method::GET, ["", "v1", "peer"]) => Ok(json!(PeerInfo {
            id: credentials.id,
            api_version: 1,
            os: std::env::consts::OS.into(),
            capabilities: [
                "devices",
                "state",
                "actions",
                "config",
                "relay",
                "operations"
            ]
            .map(str::to_owned)
            .into(),
            relay_peer_id: Some(credentials.relay_key().public().to_peer_id().to_string()),
        })),
        (&Method::GET, ["", "v1", "devices"]) => Ok(json!({ "devices": controller.devices()? })),
        (&Method::GET, ["", "v1", "devices", id, "state"]) => {
            controller.state(id, credentials.id).await
        }
        (&Method::POST, ["", "v1", "devices", id, "actions"]) => {
            let id = (*id).to_owned();
            let bytes = bounded_body(request, 128 * 1024, "Action").await?;
            match serde_json::from_slice(&bytes) {
                Ok(action) => controller.action(&id, action, credentials.id).await,
                Err(_) => operations::device_action(controller, credentials.id, &id, &bytes).await,
            }
        }
        _ => Err(ApiError(
            StatusCode::NOT_FOUND,
            "Unknown Frog API route or method".into(),
        )),
    }
    .map(|value| json_response(StatusCode::OK, value))
}

async fn forward(
    controller: &Controller,
    request: Request<Incoming>,
    path: &str,
    peer: super::Executor,
    incoming: bool,
) -> ApiResult<Response<Full<Bytes>>> {
    if incoming
        || path.starts_with("/v1/peers/")
        || path.starts_with("/v1/relay?")
        || path == "/v1/relay"
    {
        return Err(ApiError(
            StatusCode::CONFLICT,
            "The request cannot be forwarded again".into(),
        ));
    }
    let settings = controller.settings()?;
    let config = peer_for(&settings, peer.id).map_err(super::device_error)?;
    let method = request.method().clone();
    let headers = request.headers().clone();
    let body = bounded_body(request, CONFIG_LIMIT, "Frog API").await?;
    let reply = PeerClient::new(config)
        .map_err(super::device_error)?
        .request(method, path, headers, body, peer.route)
        .await
        .map_err(super::device_error)?;
    Ok(response_from_peer(reply))
}

fn response_from_peer(reply: Reply) -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::new(reply.body));
    *response.status_mut() = reply.status;
    for name in [
        CONTENT_TYPE,
        ETAG,
        CACHE_CONTROL,
        hyper::header::ACCEPT_RANGES,
        hyper::header::CONTENT_RANGE,
    ] {
        for value in reply.headers.get_all(&name) {
            response.headers_mut().append(name.clone(), value.clone());
        }
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        devices::{
            frog::{FrogConfig, WakeSettings},
            power::PowerAction,
        },
        frog_api::client::PeerClient,
    };

    #[tokio::test]
    async fn config_sync_uses_the_existing_authenticated_config_resource() {
        use automerge::{AutoCommit, ROOT, ReadDoc, transaction::Transactable};
        use base64::{Engine, engine::general_purpose::STANDARD};

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("frog.toml");
        let credentials = Credentials::initialize(&settings_path(&path)).unwrap();
        let token = credentials.token().unwrap();
        let peer = Uuid::new_v4();
        let entry = Uuid::new_v4();
        let group = Uuid::new_v4().to_string();
        std::fs::write(&path, format!(r#"version = 1
[[devices]]
id = "{entry}"
name = "Sync peer"
[devices.settings]
type = "frog"
host = "127.0.0.1"
port = 47921
peer_id = "{peer}"
mac = ""
broadcast = "255.255.255.255"
"#)).unwrap();
        let mut document = AutoCommit::new();
        document.put(ROOT, "group", group.as_str()).unwrap();
        std::fs::write(path.with_file_name("frog-sync.json"), serde_json::to_vec(&json!({
            "mode": "active",
            "peers": [entry],
            "document": STANDARD.encode(document.save()),
            "baseline": {},
        })).unwrap()).unwrap();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let url = format!("http://{}/v1/config", listener.local_addr().unwrap());
        let task = tokio::spawn(serve(listener, settings_path(&path), controller(path, None, true)));
        let client = http_client(Duration::from_secs(5)).unwrap();
        let request = || client.post(&url)
            .header(CONTENT_TYPE, crate::frog_api::sync::CONTENT_TYPE)
            .body(peer.as_bytes().to_vec());
        assert_eq!(request().send().await.unwrap().status(), StatusCode::UNAUTHORIZED);
        let reply = request().bearer_auth(&token).send().await.unwrap();
        assert_eq!(reply.status(), StatusCode::OK);
        let received = AutoCommit::load(&reply.bytes().await.unwrap()).unwrap();
        let (value, _) = received.get(ROOT, "group").unwrap().unwrap();
        assert_eq!(value.as_str(), Some(group.as_str()));
        let reply = client.get(&url).bearer_auth(&token).send().await.unwrap();
        assert_eq!(reply.headers().get(CONTENT_TYPE).unwrap(), "application/toml");
        assert!(reply.headers().contains_key(ETAG));
        task.abort();
    }

    #[tokio::test]
    async fn intelpark_uses_the_local_installation_even_with_a_remote_default() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("frog.toml");
        let credentials = Credentials::initialize(&settings_path(&path)).unwrap();
        let remote = Uuid::new_v4();
        let gate_id = Uuid::new_v4();
        std::fs::write(&path, format!(r#"version = 1
device_executor = "{remote}"
[[devices]]
id = "{gate_id}"
name = "Gate"
[devices.settings]
type = "gate"
phone = "15551234567"
gate_id = 1
property = "Test"
"#)).unwrap();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        let server = tokio::spawn(serve(listener, settings_path(&path), controller(path, None, true)));
        let client = http_client(Duration::from_secs(5)).unwrap();
        let token = credentials.token().unwrap();

        let form = client.post(format!("{base}/operations")).bearer_auth(&token).json(&json!({
            "operation": "intelpark",
            "args": { "request": { "type": "openable_gates" } }
        })).send().await.unwrap();
        assert_eq!(form.status(), StatusCode::BAD_GATEWAY);
        assert_eq!(form.json::<Value>().await.unwrap()["error"], "Sign in to Intelpark first");
        let state = client.get(format!("{base}/devices/{gate_id}/state")).bearer_auth(&token)
            .send().await.unwrap();
        assert_eq!(state.status(), StatusCode::BAD_GATEWAY);
        assert_eq!(state.json::<Value>().await.unwrap()["error"], "Sign in to Intelpark first");
        server.abort();
    }

    #[tokio::test]
    async fn forwards_device_operations_and_conditional_config_to_the_executor() {
        let local = tempfile::tempdir().unwrap();
        let remote = tempfile::tempdir().unwrap();
        let local_path = local.path().join("frog.toml");
        let remote_path = remote.path().join("frog.toml");
        let local_creds = Credentials::initialize(&settings_path(&local_path)).unwrap();
        let remote_creds = Credentials::initialize(&settings_path(&remote_path)).unwrap();
        let dest = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let dest_port = dest.local_addr().unwrap().port();
        let lamp_id = Uuid::new_v4();
        let lamp = |name: &str| format!(
            r#"[[devices]]
id = "{lamp_id}"
name = "{name}"
[devices.settings]
type = "bedside_lamp"
ip = "127.0.0.1"
device_id = 12
token = ""
"#
        );
        let peer = format!(
            r#"[[devices]]
id = "{}"
name = "Executor"
[devices.settings]
type = "frog"
host = "127.0.0.1"
port = {dest_port}
peer_id = "{}"
token = "{}"
mac = ""
broadcast = "255.255.255.255"
"#,
            Uuid::new_v4(), remote_creds.id, remote_creds.token().unwrap(),
        );
        let local_config = format!("version = 1\ndevice_executor = \"{}\"\n{peer}{}", remote_creds.id, lamp("Catalog"));
        std::fs::write(&local_path, &local_config).unwrap();
        std::fs::write(&remote_path, format!("version = 1\ndevice_executor = \"{}\"\n{}", local_creds.id, lamp("Authoritative"))).unwrap();
        let dest = tokio::spawn(serve(dest, settings_path(&remote_path), controller(remote_path.clone(), None, true)));
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        let listener = tokio::spawn(serve(listener, settings_path(&local_path), controller(local_path.clone(), None, true)));
        let client = http_client(Duration::from_secs(6)).unwrap();
        let token = local_creds.token().unwrap();
        let response = client.post(format!("{base}/operations")).bearer_auth(&token).json(&json!({
            "operation": "get_lamp_config",
            "args": { "deviceId": lamp_id }
        })).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.json::<Value>().await.unwrap()["name"], "Authoritative");
        let state = client.get(format!("{base}/devices/{lamp_id}/state"))
            .bearer_auth(&token).send().await.unwrap();
        assert_eq!(state.status(), StatusCode::BAD_GATEWAY);
        assert_eq!(state.json::<Value>().await.unwrap()["error"], "Set the bedside lamp token in Settings");
        let config_url = format!("{base}/peers/{}/config", remote_creds.id);
        let response = client.get(&config_url).bearer_auth(&token).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let etag = response.headers().get(ETAG).unwrap().clone();
        let body = response.text().await.unwrap();
        let changed = body.replace("Authoritative", "Renamed");
        assert_eq!(client.put(&config_url).bearer_auth(&token).header(IF_MATCH, etag.clone())
            .body(changed.clone()).send().await.unwrap().status(), StatusCode::NO_CONTENT);
        assert_eq!(client.put(&config_url).bearer_auth(&token).header(IF_MATCH, etag)
            .body(body).send().await.unwrap().status(), StatusCode::PRECONDITION_FAILED);
        assert!(config::export_file(&remote_path).unwrap().contains("Renamed"));
        assert_eq!(std::fs::read_to_string(local_path).unwrap(), local_config);
        for mode in ["relay_only", "never", "always"] {
            let set = client.post(format!("{base}/operations")).bearer_auth(&token).json(&json!({
                "operation": "set_device_executor_mode",
                "args": { "mode": mode }
            })).send().await.unwrap();
            assert_eq!(set.status(), StatusCode::OK);
            let settings = client.post(format!("{base}/operations")).bearer_auth(&token).json(&json!({
                "operation": "device_executors"
            })).send().await.unwrap().json::<Value>().await.unwrap();
            assert_eq!(settings["mode"], mode);
            assert_eq!(settings["executor"], remote_creds.id.to_string());
            let response = client.post(format!("{base}/operations")).bearer_auth(&token).json(&json!({
                "operation": "get_lamp_config",
                "args": { "deviceId": lamp_id }
            })).send().await.unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            let expected_name = if mode == "always" { "Renamed" } else { "Catalog" };
            assert_eq!(response.json::<Value>().await.unwrap()["name"], expected_name);
        }
        dest.abort();
        listener.abort();
    }

    async fn wait_for_listener(credentials: &Credentials, port: u16) {
        timeout(Duration::from_secs(6), async {
            while !owns_listener(credentials, port).await {
                sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .expect("Frog should own the LAN listener");
    }

    #[tokio::test]
    async fn startup_generates_a_token_and_recovers_from_receiver_exit() {
        let directory = tempfile::tempdir().unwrap();
        let config_path = directory.path().join("frog.toml");
        let reserved = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).await.unwrap();
        let port = reserved.local_addr().unwrap().port();
        drop(reserved);

        let first = tokio::spawn(run(config_path.clone(), port, None, None));
        let path = settings_path(&config_path);
        let credentials = timeout(Duration::from_secs(5), async {
            loop {
                if let Ok(credentials) = Credentials::read(&path) {
                    break credentials;
                }
                sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(credentials.token().unwrap().len(), 64);
        wait_for_listener(&credentials, port).await;

        let state = ApiState::default();
        let second = tokio::spawn(async move { run(config_path, port, Some(&state), None).await });
        first.abort();
        let _ = first.await;
        wait_for_listener(&credentials, port).await;
        second.abort();
        let _ = second.await;
    }

    #[tokio::test]
    async fn host_token_authenticates_peer_state_and_rotation_keeps_identity() {
        let directory = tempfile::tempdir().unwrap();
        let config_path = directory.path().join("frog.toml");
        let path = settings_path(&config_path);
        let original = Credentials::initialize(&path).unwrap();
        let mut legacy = serde_json::to_value(&original).unwrap();
        let old_token = original.token().unwrap();
        legacy.as_object_mut().unwrap().remove("api_token");
        legacy["clients"] = json!([{ "name": "Old client", "token_hash": [123] }]);
        std::fs::write(&path, legacy.to_string()).unwrap();
        let credentials = Credentials::initialize(&path).unwrap();
        assert_eq!(original.id, credentials.id);
        assert!(!credentials.authorize(&format!("Bearer {old_token}")));
        let token = credentials.token().unwrap();

        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let power = Arc::new(Semaphore::new(1));
        let _prevent_power_action = power.acquire().await.unwrap();
        let controller = Arc::new(Controller {
            config_path,
            power: Arc::clone(&power),
            battery: Source::default(),
            media: Default::default(),
            app: None,
            headless: false,
        });
        let server = tokio::spawn(serve(listener, path.clone(), controller));
        let http = http_client(Duration::from_secs(5)).unwrap();
        let base = format!("http://127.0.0.1:{port}/v1");
        assert_eq!(
            http.get(format!("{base}/peer"))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );

        let mut config = FrogConfig {
            host: "127.0.0.1".into(),
            port,
            peer_id: Some(credentials.id),
            relay_peer_id: None,
            token: token.clone(),
            actions: Vec::new(),
            wake: WakeSettings {
                mac: String::new(),
                broadcast: Ipv4Addr::BROADCAST,
            },
        };
        let peer = PeerClient::new(&config).unwrap();
        assert_eq!(peer.identify().await.unwrap().id, credentials.id);
        let state = peer.state().await.unwrap();
        assert_eq!(state.os, std::env::consts::OS);
        assert!(state.online);
        let power_result = peer.power(PowerAction::Sleep).await.err().unwrap();
        if state.actions.contains(&PowerAction::Sleep) {
            assert_eq!(power_result, "A power command is already running");
        } else {
            assert!(power_result.contains("does not support"));
        }

        Credentials::rotate(&path).unwrap();
        assert!(peer.state().await.is_err());
        let rotated = Credentials::read(&path).unwrap();
        assert_eq!(rotated.id, credentials.id);
        config.token = rotated.token().unwrap();
        assert_eq!(
            PeerClient::new(&config)
                .unwrap()
                .state()
                .await
                .unwrap()
                .peer_id,
            credentials.id
        );
        config.peer_id = Some(Uuid::new_v4());
        assert_eq!(
            PeerClient::new(&config)
                .unwrap()
                .state()
                .await
                .err()
                .as_deref(),
            Some("The address belongs to a different Frog instance")
        );
        server.abort();
    }

    #[tokio::test]
    async fn config_api_requires_auth_and_rejects_invalid_or_stale_replacements() {
        let directory = tempfile::tempdir().unwrap();
        let config_path = directory.path().join("frog.toml");
        let credentials_path = settings_path(&config_path);
        let credentials = Credentials::initialize(&credentials_path).unwrap();
        let token = credentials.token().unwrap();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let controller = Arc::new(Controller {
            config_path: config_path.clone(),
            power: Arc::new(Semaphore::new(1)),
            battery: Source::default(),
            media: Default::default(),
            app: None,
            headless: false,
        });
        let server = tokio::spawn(serve(listener, credentials_path.clone(), controller));
        let http = http_client(Duration::from_secs(5)).unwrap();
        let config_url = format!("{url}/config");
        let get = || http.get(&config_url).bearer_auth(&token);
        let put = |body: String| {
            http.put(&config_url)
                .bearer_auth(&token)
                .header(CONTENT_TYPE, "application/toml")
                .body(body)
        };

        assert_eq!(
            http.get(&config_url).send().await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            http.put(&config_url)
                .body("version = 1\ndevices = []")
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        let first = get().send().await.unwrap();
        assert_eq!(first.status(), StatusCode::OK);
        assert_eq!(first.headers()[CONTENT_TYPE], "application/toml");
        assert_eq!(first.headers()[CACHE_CONTROL], "no-store");
        let etag = first.headers()[ETAG].clone();
        assert_eq!(
            config::parse(&first.text().await.unwrap())
                .unwrap()
                .devices
                .len(),
            0
        );
        assert!(!config_path.exists());

        let peer_id = Uuid::new_v4();
        let peer_token = "ab".repeat(32);
        let valid = format!(
            r#"version = 1
[[devices]]
id = "fa9ed607-65ef-4369-8457-169a4ee6b0b2"
name = "Phone"
[devices.settings]
type = "frog"
host = "192.168.1.50"
port = 47921
peer_id = "{peer_id}"
token = "{peer_token}"
mac = ""
broadcast = "255.255.255.255"
"#
        );
        let saved = put(valid.clone())
            .header(IF_MATCH, etag.clone())
            .send()
            .await
            .unwrap();
        assert_eq!(saved.status(), StatusCode::NO_CONTENT);
        let after = get().send().await.unwrap();
        assert_ne!(after.headers()[ETAG], etag);
        let snapshot = after.text().await.unwrap();
        assert!(snapshot.contains(&peer_token));

        assert_eq!(
            put(valid.replace("Phone", "Stale"))
                .header(IF_MATCH, etag)
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::PRECONDITION_FAILED
        );
        assert_eq!(
            put(valid.replace("port = 47921", "port = 0"))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            put("x".repeat(CONFIG_LIMIT + 1))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::PAYLOAD_TOO_LARGE
        );
        assert_eq!(get().send().await.unwrap().text().await.unwrap(), snapshot);
        let inventory = http
            .get(format!("{url}/devices"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap();
        assert_eq!(inventory["devices"][1]["name"], "Phone");
        let identity = Credentials::read(&credentials_path).unwrap();
        assert_eq!(identity.id, credentials.id);
        assert_eq!(identity.token().unwrap(), token);
        server.abort();
    }
}
