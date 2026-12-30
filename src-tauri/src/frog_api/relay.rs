use super::{credentials::Credentials, server, settings_path, Controller};
use futures::StreamExt;
use http_body_util::{Empty, Full};
use hyper::{
    body::{Bytes, Incoming},
    header, Request, Response, StatusCode,
};
use hyper_util::rt::TokioIo;
use libp2p::{
    connection_limits, identity,
    multiaddr::Protocol,
    noise, relay,
    swarm::{
        behaviour::toggle::Toggle,
        dial_opts::{DialOpts, PeerCondition},
        NetworkBehaviour, SwarmEvent,
    },
    yamux, Multiaddr, PeerId, StreamProtocol, SwarmBuilder,
};
use serde::{Deserialize, Serialize};
use std::{
    io::{self, Write},
    net::{Ipv4Addr, SocketAddr},
    num::NonZeroU32,
    path::Path,
    sync::Arc,
    time::Duration,
};
use tokio::{
    net::TcpStream,
    sync::{mpsc, oneshot, RwLock, Semaphore},
    task::JoinSet,
    time::{interval, timeout},
};
use tokio_util::compat::FuturesAsyncReadCompatExt;

#[cfg(target_os = "android")]
mod android;

pub(super) const PATH: &str = "/v1/relay";
const API_PROTOCOL: StreamProtocol = StreamProtocol::new("/frog/http/1");
const RETRY: Duration = Duration::from_secs(3);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub(crate) enum Settings {
    #[default]
    Off,
    UseRelay {
        address: String,
        peer_id: String,
    },
    HostRelay {
        address: String,
    },
}

impl Settings {
    fn path(config_path: &Path) -> std::path::PathBuf {
        config_path.with_file_name("frog-relay.json")
    }

    pub fn read(config_path: &Path) -> Result<Self, String> {
        match std::fs::read(Self::path(config_path)) {
            Ok(source) => serde_json::from_slice(&source).map_err(|e| e.to_string()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::Off),
            Err(error) => Err(error.to_string()),
        }
    }

    pub fn save(&self, config_path: &Path) -> Result<(), String> {
        self.validate()?;
        let path = Self::path(config_path);
        let _guard = crate::config::lock(&path)?;
        let mut file =
            tempfile::NamedTempFile::new_in(path.parent().ok_or("Missing data directory")?)
                .map_err(|e| e.to_string())?;
        serde_json::to_writer(file.as_file_mut(), self).map_err(|e| e.to_string())?;
        file.flush().map_err(|e| e.to_string())?;
        file.persist(path).map_err(|e| e.to_string())?;
        Ok(())
    }

    fn validate(&self) -> Result<(), String> {
        match self {
            Self::Off => Ok(()),
            Self::UseRelay { address, peer_id } => relay_address(address, peer_id).map(|_| ()),
            Self::HostRelay { address } => websocket_address(address).map(|_| ()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{host_config, PeerId, Settings};
    use serde_json::json;
    use std::time::{Duration, Instant};

    #[test]
    fn hosting_ignores_allowlists_from_saved_settings() {
        let address = "wss://frog.example.com/v1/relay";
        let settings: Settings = serde_json::from_value(json!({
            "mode": "host_relay",
            "address": address,
            "allowed_peers": ["old-peer-id"]
        })).unwrap();
        settings.validate().unwrap();
        assert_eq!(serde_json::to_value(settings).unwrap(), json!({
            "mode": "host_relay",
            "address": address
        }));
    }

    #[test]
    fn proxied_clients_have_independent_circuit_budgets() {
        let mut config = host_config();
        let bridge = "/ip4/127.0.0.1/tcp/47921/ws".parse().unwrap();
        let now = Instant::now();
        let peers = [PeerId::random(), PeerId::random(), PeerId::random()];
        let mut allow = |peer, time| {
            config.circuit_src_rate_limiters.iter_mut().all(|limit| limit.try_next(peer, &bridge, time))
        };
        for peer in peers {
            for _ in 0..30 {
                assert!(allow(peer, now));
            }
            assert!(!allow(peer, now));
        }
        assert!(allow(peers[0], now + Duration::from_secs(1)));
    }
}

pub(super) fn parse_peer(value: &str) -> Result<PeerId, String> {
    value
        .parse()
        .map_err(|_| "Invalid Frog relay peer ID".into())
}

fn relay_address(address: &str, peer_id: &str) -> Result<Multiaddr, String> {
    Ok(websocket_address(address)?.with(Protocol::P2p(parse_peer(peer_id)?)))
}

fn websocket_address(address: &str) -> Result<Multiaddr, String> {
    let url = reqwest::Url::parse(address).map_err(|_| "Enter the relay WebSocket address")?;
    if !matches!(url.scheme(), "ws" | "wss")
        || !matches!(url.path(), "/" | PATH)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("Use a ws:// or wss:// address for the Frog relay".into());
    }
    let host = url.host_str().ok_or("Enter a relay hostname")?;
    let mut address = Multiaddr::empty();
    if let Ok(ip) = host.parse::<Ipv4Addr>() {
        address.push(Protocol::Ip4(ip));
    } else if let Ok(ip) = host.trim_start_matches('[').trim_end_matches(']').parse() {
        address.push(Protocol::Ip6(ip));
    } else {
        address.push(Protocol::Dns(host.to_owned().into()));
    }
    address.push(Protocol::Tcp(
        url.port_or_known_default().ok_or("Invalid relay port")?,
    ));
    address.push(if url.scheme() == "wss" {
        Protocol::Wss(PATH.into())
    } else {
        Protocol::Ws(PATH.into())
    });
    Ok(address)
}

#[derive(Clone)]
struct Outbound {
    control: libp2p_stream::Control,
    dial: mpsc::Sender<Dial>,
}

type Dial = (PeerId, oneshot::Sender<bool>);

#[derive(Default)]
struct Runtime {
    outbound: Option<Outbound>,
    proxy: Option<SocketAddr>,
    ready: bool,
    error: Option<String>,
}

static RUNTIME: RwLock<Runtime> = RwLock::const_new(Runtime {
    outbound: None,
    proxy: None,
    ready: false,
    error: None,
});
static UPGRADES: Semaphore = Semaphore::const_new(40);

#[derive(Serialize)]
pub(crate) struct Status {
    settings: Settings,
    peer_id: String,
    connected: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

pub(super) async fn status(
    config_path: &Path,
    credentials: &Credentials,
) -> Result<Status, String> {
    let runtime = RUNTIME.read().await;
    Ok(Status {
        settings: Settings::read(config_path)?,
        peer_id: credentials.relay_key().public().to_peer_id().to_string(),
        connected: runtime.ready,
        error: runtime.error.clone(),
    })
}

pub(super) async fn supervise(controller: Arc<Controller>) {
    let key = loop {
        if let Ok(credentials) = Credentials::initialize(&settings_path(&controller.config_path)) {
            break credentials.relay_key();
        }
        tokio::time::sleep(RETRY).await;
    };
    let mut updates = interval(RETRY);
    let mut current = Settings::Off;
    let mut tasks = JoinSet::new();
    *RUNTIME.write().await = Runtime::default();
    loop {
        tokio::select! {
            _ = updates.tick() => {}
            Some(result) = tasks.join_next(), if !tasks.is_empty() => {
                if let Ok(Err(error)) = result {
                    eprintln!("Frog relay: {error}");
                    RUNTIME.write().await.error = Some(error);
                }
                continue;
            }
        }
        let Ok(settings) = Settings::read(&controller.config_path) else {
            continue;
        };
        if current == settings && (current == Settings::Off || !tasks.is_empty()) {
            continue;
        }
        tasks.shutdown().await;
        *RUNTIME.write().await = Runtime::default();
        current = settings;
        if current != Settings::Off {
            tasks.spawn(run(key.clone(), current.clone(), controller.clone()));
        }
    }
}

#[allow(unreachable_code)]
#[derive(NetworkBehaviour)]
struct Network {
    relay_client: relay::client::Behaviour,
    relay_server: Toggle<relay::Behaviour>,
    limits: connection_limits::Behaviour,
    streams: libp2p_stream::Behaviour,
}

fn host_config() -> relay::Config {
    // The WebSocket bridge dials on loopback, so libp2p sees one IP for every client.
    relay::Config {
        max_circuit_bytes: 64 * 1024 * 1024,
        max_reservations_per_peer: 1,
        reservation_rate_limiters: Vec::new(),
        circuit_src_rate_limiters: Vec::new(),
        ..Default::default()
    }
    .reservation_rate_per_peer(NonZeroU32::new(8).unwrap(), Duration::from_secs(5))
    .circuit_src_per_peer(NonZeroU32::new(30).unwrap(), Duration::from_secs(1))
}

async fn run(
    key: identity::Keypair,
    settings: Settings,
    controller: Arc<Controller>,
) -> Result<(), String> {
    let host = matches!(settings, Settings::HostRelay { .. });
    let address = match &settings {
        Settings::UseRelay { address, peer_id } => Some(relay_address(address, peer_id)?),
        _ => None,
    };
    let transport = SwarmBuilder::with_existing_identity(key).with_tokio();
    #[cfg(not(target_os = "android"))]
    let transport = transport
        .with_websocket(noise::Config::new, yamux::Config::default)
        .await
        .map_err(|e| e.to_string())?;
    #[cfg(target_os = "android")]
    let transport = transport
        .with_other_transport(android::websocket)
        .map_err(|e| e.to_string())?;

    let mut swarm = transport
        .with_relay_client(noise::Config::new, yamux::Config::default)
        .map_err(|e| e.to_string())?
        .with_behaviour(|key, relay_client| Network {
            relay_client,
            relay_server: host
                .then(|| relay::Behaviour::new(key.public().to_peer_id(), host_config()))
                .into(),
            limits: connection_limits::Behaviour::new(
                connection_limits::ConnectionLimits::default()
                    .with_max_pending_incoming(Some(16))
                    .with_max_established(Some(40))
                    .with_max_established_per_peer(Some(4)),
            ),
            streams: libp2p_stream::Behaviour::new(),
        })
        .unwrap_or_else(|error| match error {})
        .with_swarm_config(|config| config.with_idle_connection_timeout(Duration::from_secs(30)))
        .build();
    if let Settings::HostRelay { address, .. } = &settings {
        let public = websocket_address(address)?;
        swarm.add_external_address(public);
    }

    let mut control = swarm.behaviour().streams.new_control();
    let mut incoming = control.accept(API_PROTOCOL).map_err(|e| e.to_string())?;
    let (dial, mut dials) = mpsc::channel::<Dial>(16);
    let mut requests = JoinSet::new();
    let mut retry = interval(RETRY);
    let listen = match &address {
        Some(address) => address.clone().with(Protocol::P2pCircuit),
        None => Multiaddr::empty()
            .with(Protocol::Ip4(Ipv4Addr::LOCALHOST))
            .with(Protocol::Tcp(0))
            .with(Protocol::Ws(PATH.into())),
    };
    let mut listener = None;
    RUNTIME.write().await.outbound = Some(Outbound { control, dial });
    loop {
        tokio::select! {
            _ = retry.tick(), if listener.is_none() => {
                listener = Some(swarm.listen_on(listen.clone()).map_err(|e| e.to_string())?);
            }
            Some((peer, registered)) = dials.recv() => {
                let connected = swarm.is_connected(&peer);
                if !connected && !host {
                    let circuit = listen.clone().with(Protocol::P2p(peer));
                    let _ = swarm.dial(DialOpts::peer_id(peer)
                        .addresses(vec![circuit])
                        .condition(PeerCondition::DisconnectedAndNotDialing)
                        .build());
                }
                let _ = registered.send(connected || !host);
            }
            Some((peer, stream)) = incoming.next() => {
                if requests.len() < 16 {
                    let controller = Arc::clone(&controller);
                    requests.spawn(server::serve_stream(stream.compat(), controller, peer));
                }
            }
            _ = requests.join_next(), if !requests.is_empty() => {}
            event = swarm.select_next_some() => match event {
                SwarmEvent::NewListenAddr { address, .. } if host => {
                    let mut runtime = RUNTIME.write().await;
                    runtime.ready = true;
                    runtime.error = None;
                    runtime.proxy = address.iter().find_map(|part| match part {
                        Protocol::Tcp(port) => Some((Ipv4Addr::LOCALHOST, port).into()),
                        _ => None,
                    });
                }
                SwarmEvent::Behaviour(NetworkEvent::RelayClient(relay::client::Event::ReservationReqAccepted { .. })) => {
                    let mut runtime = RUNTIME.write().await;
                    runtime.ready = true;
                    runtime.error = None;
                }
                SwarmEvent::Behaviour(NetworkEvent::RelayServer(relay::Event::ReservationReqAccepted {
                    src_peer_id, renewed: false,
                })) => {
                    eprintln!("Frog relay reserved a connection for {src_peer_id}");
                }
                SwarmEvent::ListenerClosed { listener_id, reason, .. } if listener == Some(listener_id) => {
                    listener = None;
                    let mut runtime = RUNTIME.write().await;
                    runtime.ready = false;
                    runtime.proxy = None;
                    runtime.error = reason.err().map(|error| error.to_string());
                }
                _ => {}
            },
        }
    }
}

pub(super) async fn open(peer: &str) -> Result<libp2p::swarm::Stream, String> {
    let peer = parse_peer(peer)?;
    let mut outbound = RUNTIME
        .read()
        .await
        .outbound
        .clone()
        .ok_or("Frog relay is unavailable")?;
    timeout(HANDSHAKE_TIMEOUT, async {
        let (registered, wait) = oneshot::channel();
        outbound
            .dial
            .send((peer, registered))
            .await
            .map_err(|_| "Frog relay stopped")?;
        if !wait.await.map_err(|_| "Frog relay stopped")? {
            return Err("The destination has not connected to this Frog relay".into());
        }
        outbound
            .control
            .open_stream(peer, API_PROTOCOL)
            .await
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|_| "Frog relay connection timed out")?
}

pub(super) async fn available() -> bool {
    RUNTIME.read().await.outbound.is_some()
}

pub(super) async fn upgrade(mut request: Request<Incoming>) -> Option<Response<Full<Bytes>>> {
    if request.method() != hyper::Method::GET || request.uri().path_and_query()?.as_str() != PATH {
        return None;
    }
    if !request
        .headers()
        .get(header::UPGRADE)?
        .to_str()
        .ok()?
        .eq_ignore_ascii_case("websocket")
    {
        return None;
    }
    let permit = UPGRADES.try_acquire().ok()?;
    let target = RUNTIME.read().await.proxy?;
    let upgraded = hyper::upgrade::on(&mut request);
    let (response, upstream) = timeout(HANDSHAKE_TIMEOUT, async {
        let socket = TcpStream::connect(target).await.ok()?;
        let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(socket))
            .await
            .ok()?;
        tokio::spawn(connection.with_upgrades());
        let mut handshake = Request::builder()
            .uri(PATH)
            .body(Empty::<Bytes>::new())
            .ok()?;
        handshake
            .headers_mut()
            .insert(header::HOST, "localhost".parse().ok()?);
        handshake
            .headers_mut()
            .insert(header::CONNECTION, "Upgrade".parse().ok()?);
        for field in [
            header::UPGRADE,
            header::SEC_WEBSOCKET_KEY,
            header::SEC_WEBSOCKET_VERSION,
        ] {
            handshake
                .headers_mut()
                .insert(field.clone(), request.headers().get(field)?.clone());
        }
        let mut response = sender.send_request(handshake).await.ok()?;
        if response.status() != StatusCode::SWITCHING_PROTOCOLS {
            return None;
        }
        let upstream = hyper::upgrade::on(&mut response).await.ok()?;
        Some((response.map(|_| Full::default()), upstream))
    })
    .await
    .ok()??;
    tokio::spawn(async move {
        let _permit = permit;
        if let Ok(Ok(client)) = timeout(HANDSHAKE_TIMEOUT, upgraded).await {
            let _ = tokio::io::copy_bidirectional(
                &mut TokioIo::new(client),
                &mut TokioIo::new(upstream),
            )
            .await;
        }
    });
    Some(response)
}
