use super::{credentials::decode_key, relay, Action, HostState, PeerInfo};
use crate::devices::{
    frog::FrogConfig,
    power::{PowerAction, PowerResult},
};
use http_body_util::{BodyExt, Full, Limited};
use hyper::{body::Bytes, header, HeaderMap, Method, Request, StatusCode, Uri};
use hyper_util::rt::TokioIo;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{
    collections::HashMap,
    net::Ipv6Addr,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
use tokio_util::compat::FuturesAsyncReadCompatExt;
use uuid::Uuid;

pub(crate) fn validate_token(token: &str) -> Result<(), String> {
    decode_key(token)
        .map(|_| ())
        .ok_or_else(|| "Paste the 64-character API token from the receiving Frog’s settings".into())
}

pub(super) fn http_client(request_timeout: Duration) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .connect_timeout(Duration::from_secs(4))
        .timeout(request_timeout)
        .build()
        .map_err(|error| error.to_string())
}

pub(crate) struct PeerClient<'a> {
    config: &'a FrogConfig,
    client: reqwest::Client,
    base: String,
}

impl<'a> PeerClient<'a> {
    pub fn new(config: &'a FrogConfig) -> Result<Self, String> {
        validate_token(&config.token)?;
        let host = &config.host;
        let authority = if host.parse::<Ipv6Addr>().is_ok() {
            format!("[{host}]:{}", config.port)
        } else {
            format!("{host}:{}", config.port)
        };
        let client = http_client(Duration::from_secs(15))?;
        Ok(Self {
            config,
            client,
            base: format!("http://{authority}/v1"),
        })
    }

    pub async fn identify(&self) -> Result<PeerInfo, String> {
        self.verified_route().await.map(|(_, peer)| peer)
    }

    pub async fn state(&self) -> Result<HostState, String> {
        let (reply, _) = self.read("/v1/devices/self/state").await?;
        let state: HostState = reply.decode()?;
        self.verify_id(state.peer_id)?;
        Ok(state)
    }

    fn verify_id(&self, id: Uuid) -> Result<(), String> {
        if self.config.peer_id.is_some_and(|expected| expected != id) {
            return Err("The address belongs to a different Frog instance".into());
        }
        Ok(())
    }

    async fn verified_route(&self) -> Result<(Route, PeerInfo), String> {
        let (reply, route) = self.read("/v1/peer").await?;
        let peer: PeerInfo = reply.decode()?;
        if peer.api_version != 1 {
            return Err("This Frog uses a different API version".into());
        }
        self.verify_id(peer.id)?;
        if matches!(route, Route::Relay) && peer.relay_peer_id != self.config.relay_peer_id {
            return Err("The relay endpoint belongs to a different Frog instance".into());
        }
        Ok((route, peer))
    }

    pub(super) async fn route(&self) -> Result<Route, String> {
        let cache = ROUTES.get_or_init(Mutex::default);
        if let Some(id) = self.config.peer_id {
            if let Some(route) = cache.lock().ok().and_then(|entries| {
                entries
                    .get(&id)
                    .filter(|entry| &entry.config == self.config && entry.expires > Instant::now())
                    .map(|entry| entry.route)
            }) {
                return Ok(route);
            }
        }
        let (route, peer) = self.verified_route().await?;
        if self.config.peer_id.is_some() {
            if let Ok(mut entries) = cache.lock() {
                entries.retain(|_, entry| entry.expires > Instant::now());
                if entries.len() >= 128 {
                    entries.clear();
                }
                entries.insert(
                    peer.id,
                    CachedRoute {
                        route,
                        config: self.config.clone(),
                        expires: Instant::now() + Duration::from_secs(20),
                    },
                );
            }
        }
        Ok(route)
    }

    async fn read(&self, path: &str) -> Result<(Reply, Route), String> {
        match self
            .exchange(
                Route::Direct,
                Method::GET,
                path,
                HeaderMap::new(),
                Bytes::new(),
            )
            .await
        {
            Ok(response) => Ok((response, Route::Direct)),
            Err(_) if self.config.relay_peer_id.is_some() && relay::available().await => self
                .exchange(
                    Route::Relay,
                    Method::GET,
                    path,
                    HeaderMap::new(),
                    Bytes::new(),
                )
                .await
                .map(|response| (response, Route::Relay)),
            Err(error) => Err(error),
        }
    }

    pub(super) async fn request(
        &self,
        method: Method,
        path: &str,
        mut headers: HeaderMap,
        body: Bytes,
        route: Option<Route>,
    ) -> Result<Reply, String> {
        let target: Uri = path.parse().map_err(|_| "Invalid Frog API path")?;
        if target.authority().is_some()
            || target.scheme().is_some()
            || !target.path().starts_with("/v1/")
        {
            return Err("Expected a Frog API path".into());
        }
        let route = match route {
            Some(route) => route,
            None => self.route().await?,
        };
        if let Some(id) = self.config.peer_id {
            headers.insert(
                "x-frog-executor",
                header::HeaderValue::from_str(&id.to_string()).map_err(|e| e.to_string())?,
            );
        }
        let result = self.exchange(route, method, path, headers, body).await;
        if result
            .as_ref()
            .map_or(true, |reply| reply.status == StatusCode::UNAUTHORIZED)
        {
            if let (Some(id), Some(cache)) = (self.config.peer_id, ROUTES.get()) {
                if let Ok(mut entries) = cache.lock() {
                    entries.remove(&id);
                }
            }
        }
        result
    }

    async fn exchange(
        &self,
        route: Route,
        method: Method,
        path: &str,
        headers: HeaderMap,
        body: Bytes,
    ) -> Result<Reply, String> {
        let headers = forwarded_headers(&headers);
        let budget = if method == Method::GET && path == "/v1/peer" {
            Duration::from_secs(3)
        } else if path == "/v1/operations" {
            Duration::from_secs(90)
        } else {
            Duration::from_secs(30)
        };
        let limit = if path.starts_with("/v1/media/") {
            24 * 1024 * 1024
        } else {
            2 * 1024 * 1024
        };
        let Some(relay_peer) = self
            .config
            .relay_peer_id
            .as_deref()
            .filter(|_| matches!(route, Route::Relay))
        else {
            let base = self.base.trim_end_matches("/v1");
            let mut response = self
                .client
                .request(method, format!("{base}{path}"))
                .timeout(budget)
                .headers(headers)
                .bearer_auth(&self.config.token)
                .body(body)
                .send()
                .await
                .map_err(|e| {
                    if e.is_timeout() {
                        "Frog did not respond in time"
                    } else {
                        "Could not connect to Frog"
                    }
                })?;
            let status = response.status();
            let headers = response.headers().clone();
            let mut body = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(|error| error.to_string())? {
                if chunk.len() > limit - body.len() {
                    return Err("The Frog API response exceeds its size limit".into());
                }
                body.extend_from_slice(&chunk);
            }
            return Ok(Reply {
                status,
                headers,
                body: body.into(),
            });
        };
        let stream = relay::open(relay_peer).await?;
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header(header::HOST, "frog")
            .header(header::CONNECTION, "close")
            .header(
                header::AUTHORIZATION,
                format!("Bearer {}", self.config.token),
            )
            .body(Full::new(body))
            .map_err(|e| e.to_string())?;
        request.headers_mut().extend(headers);
        tokio::time::timeout(budget, async {
            let (mut sender, connection) =
                hyper::client::conn::http1::handshake(TokioIo::new(stream.compat()))
                    .await
                    .map_err(|e| e.to_string())?;
            let driver = tokio::spawn(connection);
            let result = async {
                let response = sender
                    .send_request(request)
                    .await
                    .map_err(|e| e.to_string())?;
                let status = response.status();
                let headers = response.headers().clone();
                let body = Limited::new(response.into_body(), limit)
                    .collect()
                    .await
                    .map_err(|e| e.to_string())?
                    .to_bytes();
                Ok(Reply {
                    status,
                    headers,
                    body,
                })
            }
            .await;
            driver.abort();
            result
        })
        .await
        .map_err(|_| "Frog did not respond through the relay")?
    }

    pub async fn power(&self, action: PowerAction) -> Result<PowerResult, String> {
        let (reply, route) = self.read("/v1/devices/self/state").await?;
        let state: HostState = reply.decode()?;
        self.verify_id(state.peer_id)?;
        if !state.actions.contains(&action) {
            return Err("This Frog host does not support the requested power action".into());
        }
        match self
            .exchange(
                route,
                Method::POST,
                "/v1/devices/self/actions",
                json_headers(),
                Bytes::from(
                    serde_json::to_vec(&Action::from_power(action)).map_err(|e| e.to_string())?,
                ),
            )
            .await
        {
            Ok(reply) if reply.status.is_success() => {
                // An accepted power transition can terminate the connection before the reply arrives.
                Ok(reply
                    .decode::<PowerReply>()
                    .map_or(PowerResult::Unconfirmed, |reply| reply.result))
            }
            Ok(reply) => reply.decode::<PowerReply>().map(|reply| reply.result),
            Err(_) => Ok(PowerResult::Unconfirmed),
        }
    }
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Route {
    #[serde(rename = "lan")]
    Direct,
    Relay,
}

struct CachedRoute {
    route: Route,
    config: FrogConfig,
    expires: Instant,
}

static ROUTES: OnceLock<Mutex<HashMap<Uuid, CachedRoute>>> = OnceLock::new();

pub(super) struct Reply {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Bytes,
}

pub(super) fn json_headers() -> HeaderMap {
    HeaderMap::from_iter([(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("application/json"),
    )])
}

fn forwarded_headers(source: &HeaderMap) -> HeaderMap {
    let mut headers = HeaderMap::new();
    for name in [
        header::CONTENT_TYPE,
        header::ACCEPT,
        header::IF_MATCH,
        header::IF_NONE_MATCH,
        header::IF_RANGE,
        header::RANGE,
    ] {
        for value in source.get_all(&name) {
            headers.append(name.clone(), value.clone());
        }
    }
    if let Some(target) = source.get("x-frog-executor") {
        headers.insert("x-frog-executor", target.clone());
    }
    headers
}

impl Reply {
    pub(super) fn decode<T: DeserializeOwned>(self) -> Result<T, String> {
        if self.status.is_success() {
            serde_json::from_slice(&self.body).map_err(|_| "Invalid response from Frog".into())
        } else {
            Err(serde_json::from_slice::<ErrorReply>(&self.body)
                .map(|reply| reply.error)
                .unwrap_or_else(|_| format!("Frog request failed ({})", self.status)))
        }
    }
}

#[derive(Deserialize)]
struct PowerReply {
    result: PowerResult,
}

#[derive(Deserialize)]
struct ErrorReply {
    error: String,
}
