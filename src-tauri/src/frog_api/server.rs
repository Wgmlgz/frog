use super::{
    battery::Source,
    client::http_client,
    credentials::{decode_key, random_key, Credentials},
    internal, settings_path, ApiError, ApiResult, Controller, PeerInfo, PORT,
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
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    convert::Infallible,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use subtle::ConstantTimeEq;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tokio::{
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
pub(crate) struct ApiState(Mutex<Option<String>>);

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

pub(crate) fn local_identity(config_path: &Path) -> Result<(Uuid, String), String> {
    let credentials = Credentials::initialize(&settings_path(config_path))?;
    Ok((credentials.id, credentials.token()?))
}

pub(crate) async fn start(app: AppHandle) {
    match config::path(&app) {
        Ok(path) => {
            run(
                path,
                PORT,
                Some(&app.state::<ApiState>()),
                Some(app.clone()),
            )
            .await
        }
        Err(error) => *app.state::<ApiState>().0.lock().await = Some(error),
    }
}

#[cfg(target_os = "windows")]
pub(crate) async fn run_background(config_path: PathBuf) {
    run(config_path, PORT, None, None).await;
}

async fn run(config_path: PathBuf, port: u16, state: Option<&ApiState>, app: Option<AppHandle>) {
    let path = settings_path(&config_path);
    let controller = Arc::new(Controller {
        config_path,
        power: Arc::new(Semaphore::new(1)),
        battery: app.as_ref().map(Source::for_app).unwrap_or_default(),
        app,
    });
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
                if !on_local_subnet(source, local) { continue; }
                let controller = Arc::clone(&controller);
                let path = path.clone();
                connections.spawn(async move {
                    let service = service_fn(|request| async {
                        Ok::<_, Infallible>(respond(&controller, &path, request, source.ip().is_loopback()).await)
                    });
                    let mut http = http1::Builder::new();
                    http.keep_alive(false);
                    let _ = timeout(Duration::from_secs(35), http.serve_connection(TokioIo::new(stream), service)).await;
                });
            }
            _ = connections.join_next(), if !connections.is_empty() => {}
        }
    }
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
    Limited::new(request.into_body(), limit)
        .collect()
        .await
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
    if path == "/v1/config" {
        return config_response(controller, request).await;
    }
    let route = path.split('/').collect::<Vec<_>>();
    match (request.method(), route.as_slice()) {
        (&Method::GET, ["", "v1", "peer"]) => Ok(json!(PeerInfo {
            id: credentials.id,
            api_version: 1,
            os: std::env::consts::OS.into(),
            capabilities: ["devices", "state", "actions", "config"]
                .map(str::to_owned)
                .into(),
        })),
        (&Method::GET, ["", "v1", "devices"]) => Ok(json!({ "devices": controller.devices()? })),
        (&Method::GET, ["", "v1", "devices", id, "state"]) => {
            controller.state(id, credentials.id).await
        }
        (&Method::POST, ["", "v1", "devices", id, "actions"]) => {
            let id = (*id).to_owned();
            let bytes = bounded_body(request, 4096, "Action").await?;
            let action = serde_json::from_slice(&bytes).map_err(|_| {
                ApiError(StatusCode::BAD_REQUEST, "Invalid Frog device action".into())
            })?;
            controller.action(&id, action, credentials.id).await
        }
        _ => Err(ApiError(
            StatusCode::NOT_FOUND,
            "Unknown Frog API route or method".into(),
        )),
    }
    .map(|value| json_response(StatusCode::OK, value))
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
            app: None,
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
            app: None,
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
