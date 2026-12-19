use crate::config::{self, DeviceEntry, DeviceSettings, DeviceSummary};
use aes::Aes128;
use cbc::cipher::{
    block_padding::{NoPadding, Pkcs7},
    BlockDecryptMut, BlockEncryptMut, KeyIvInit,
};
use curve25519_dalek::montgomery::MontgomeryPoint;
use mdns_sd::{ResolvedService, ServiceDaemon, ServiceEvent};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    net::{Ipv4Addr, SocketAddrV4, UdpSocket},
    sync::Mutex,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager};
use uuid::Uuid;

const SERVICE: &str = "_syncleo._udp.local.";
const ACK: u8 = 0;
const CMD: u8 = 1;
const HANDSHAKE: u8 = 0;
const MODE: u8 = 1;
const TARGET: u8 = 2;
const ERROR: u8 = 7;
const SOUND: u8 = 9;
const TEMPERATURE: u8 = 20;
const BACKLIGHT: u8 = 28;
const CHILD_LOCK: u8 = 30;
const WEIGHT: u8 = 43;
const NIGHT_LIGHT: u8 = 50;
const NIGHT_COLOR: u8 = 66;
const PING: u8 = 255;

fn default_quick_temperatures() -> [u8; 2] {
    [70, 100]
}

fn quick_temperature_pair(temperatures: &[u8]) -> Result<[u8; 2], &'static str> {
    match temperatures {
        [first, last] | [first, _, last] => Ok([*first, *last]),
        _ => Err("Expected two kettle quick temperatures"),
    }
}

fn deserialize_quick_temperatures<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<[u8; 2], D::Error> {
    let temperatures = Vec::<u8>::deserialize(deserializer)?;
    quick_temperature_pair(&temperatures).map_err(serde::de::Error::custom)
}

fn valid_target(temperature: u8) -> bool {
    (30..=100).contains(&temperature) && temperature % 5 == 0
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct KettleConfig {
    pub ip: Ipv4Addr,
    pub mac: String,
    model_id: u16,
    token: String,
    #[serde(
        default = "default_quick_temperatures",
        deserialize_with = "deserialize_quick_temperatures"
    )]
    pub quick_temperatures: [u8; 2],
}

impl KettleConfig {
    pub(crate) fn validate(&self) -> Result<(), String> {
        if self.ip.is_unspecified()
            || self.ip.is_broadcast()
            || self.ip.is_multicast()
            || decode::<6>(&self.mac).is_none()
            || decode::<16>(&self.token).is_none()
            || model(self.model_id).is_none()
        {
            return Err("Invalid Polaris kettle settings".into());
        }
        if !self.quick_temperatures.into_iter().all(valid_target) {
            return Err("Choose temperatures from 30 to 100 °C in steps of 5 °C".into());
        }
        Ok(())
    }

    fn same_connection(&self, other: &Self) -> bool {
        self.ip == other.ip && self.mac == other.mac
            && self.model_id == other.model_id && self.token == other.token
    }
}

fn decode<const N: usize>(value: &str) -> Option<[u8; N]> {
    let mut bytes = [0; N];
    hex::decode_to_slice(value, &mut bytes).ok()?;
    Some(bytes)
}

// Syncleo model IDs distinguish hardware revisions sold under the same name.
fn model(id: u16) -> Option<&'static str> {
    Some(match id {
        29 | 38 | 54 | 59 | 63 | 97 | 117 | 208 => "PWK-1712CGLD",
        83 => "PWK-1712CGLD-RGB",
        6 | 52 | 57 | 61 | 82 | 86 | 105 | 106 | 177 | 194 | 196 => "PWK-1725CGLD",
        2 | 51 | 56 | 60 | 98 | 188 | 223 | 262 | 263 | 275 | 294 => "PWK-1775CGLD",
        8 | 53 | 58 | 62 | 185 => "PWK-1755CAD",
        36 => "PWK-17107CGLD",
        37 => "PWK-7111CGLD",
        67 | 84 => "PWK-1720CGLD",
        85 => "PWK-1775CGLD-SMART",
        121 => "PWK-1774CAD",
        139 => "PWK-1775CGLD-VOICE",
        164 => "PWK-1728CGLDA",
        165 => "PWK-1755CAD-VOICE",
        175 | 254 => "PWK-1823CGLD",
        176 | 255 => "PWK-1841CGLD",
        189 | 260 | 308 => "PWK-1746CA",
        205 => "PWK-1538CC",
        209 => "PWK-1729CAD",
        244 => "PWK-1716CGLD",
        245 => "PWK-0105",
        253 => "PWK-1715",
        271 => "PWK-1701CGLD",
        _ => return None,
    })
}

pub(crate) fn name(id: u16) -> String {
    format!("Polaris {}", model(id).unwrap_or("kettle"))
}

#[derive(Clone)]
pub(crate) struct Advertisement {
    pub ip: Ipv4Addr,
    pub mac: String,
    pub model_id: u16,
    port: u16,
    public: [u8; 32],
}

fn advertisement(info: &ResolvedService) -> Option<Advertisement> {
    let property = |key| info.get_property_val_str(key);
    if !property("vendor")?.eq_ignore_ascii_case("polaris")
        || property("curve")? != "29"
        || property("protocol")? != "2"
        || info.get_port() == 0
    {
        return None;
    }
    let model_id = property("devtype")?.parse().ok()?;
    model(model_id)?;
    let mac = property("macaddr")?
        .replace([':', '-'], "")
        .to_ascii_lowercase();
    decode::<6>(&mac)?;
    Some(Advertisement {
        ip: info.get_addresses_v4().into_iter().min()?,
        mac,
        model_id,
        port: info.get_port(),
        public: decode(property("public")?)?,
    })
}

pub(crate) fn discover(
    app: &AppHandle,
    matches: impl Fn(&Advertisement) -> bool,
    first_only: bool,
) -> Result<Vec<Advertisement>, String> {
    #[cfg(target_os = "android")]
    let _multicast = {
        use tauri_plugin_tv_python::TvPythonExt;
        app.tv_python()
            .acquire_multicast()
            .map_err(|e| e.to_string())?
    };
    #[cfg(not(target_os = "android"))]
    let _ = app;
    browse(matches, first_only)
}

fn browse(
    matches: impl Fn(&Advertisement) -> bool,
    first_only: bool,
) -> Result<Vec<Advertisement>, String> {
    let daemon = ServiceDaemon::new().map_err(|e| e.to_string())?;
    let result = (|| {
        let events = daemon.browse(SERVICE).map_err(|e| e.to_string())?;
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut found = HashMap::new();
        while let Ok(event) = events.recv_deadline(deadline) {
            if let ServiceEvent::ServiceResolved(info) = event {
                if let Some(device) = advertisement(&info).filter(&matches) {
                    found.insert(device.mac.clone(), device);
                    if first_only {
                        break;
                    }
                }
            }
        }
        Ok(found.into_values().collect())
    })();
    let _ = daemon.shutdown();
    result
}

fn read_token(value: &str, device: &Advertisement) -> Result<String, String> {
    let value = value.trim();
    if decode::<16>(value).is_some() {
        return Ok(value.to_ascii_lowercase());
    }
    let invalid = "Paste the Polaris device-share link or its 32-character token";
    let url = reqwest::Url::parse(value).map_err(|_| invalid)?;
    let path = match (url.scheme(), url.host_str()) {
        ("polaris", Some("device-share")) => url.path(),
        ("https", Some("l.polaris-iot.com")) => {
            url.path().strip_prefix("/device-share").ok_or(invalid)?
        }
        _ => return Err(invalid.into()),
    };
    let expected = format!("/polaris/{}/{}", device.model_id, device.mac);
    if !path.eq_ignore_ascii_case(&expected) {
        return Err("This share link belongs to a different device".into());
    }
    let token = url
        .query_pairs()
        .find(|(key, _)| key == "token")
        .map(|(_, token)| token);
    token
        .filter(|token| decode::<16>(token).is_some())
        .map(|token| token.to_ascii_lowercase())
        .ok_or_else(|| invalid.into())
}

#[derive(Clone, Default, Serialize)]
pub(crate) struct KettleState {
    model: String,
    firmware: String,
    mode: Option<u8>,
    modes: Vec<u8>,
    temperature: Option<f32>,
    target: Option<f32>,
    sound: Option<bool>,
    backlight: Option<bool>,
    child_lock: Option<bool>,
    night_light: Option<bool>,
    night_color: Option<Vec<u8>>,
    weight: Option<u16>,
    error: Option<u8>,
}

impl KettleState {
    fn new(model_id: u16) -> Self {
        let mut modes = vec![0, 1, 3, 4, 5];
        if matches!(model_id, 205 | 262 | 294) {
            modes.insert(2, 2);
        }
        if matches!(
            model_id,
            2 | 8
                | 51
                | 53
                | 56
                | 58
                | 60
                | 62
                | 85
                | 98
                | 139
                | 165
                | 185
                | 188
                | 205
                | 223
                | 262
                | 263
                | 275
                | 294
        ) {
            modes.push(6);
        }
        Self {
            model: name(model_id),
            modes,
            ..Self::default()
        }
    }

    fn update(&mut self, message: &[u8]) {
        match message {
            [MODE, mode] => self.mode = Some(*mode),
            [TARGET, whole, cents] => {
                self.target = Some(f32::from(*whole) + f32::from(*cents) / 100.0)
            }
            [TEMPERATURE, whole, cents] => {
                self.temperature = Some(f32::from(*whole) + f32::from(*cents) / 100.0);
            }
            [SOUND, value] => self.sound = Some(*value != 0),
            [BACKLIGHT, value] => self.backlight = Some(*value != 0),
            [CHILD_LOCK, value] => self.child_lock = Some(*value != 0),
            [NIGHT_LIGHT, value] => self.night_light = Some(*value != 0),
            [NIGHT_COLOR, channels @ ..] if (1..=4).contains(&channels.len()) => {
                self.night_color = Some(channels.to_vec());
            }
            [WEIGHT, low, high] => self.weight = Some(u16::from_le_bytes([*low, *high])),
            [ERROR, error] => self.error = Some(*error),
            _ => {}
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Action {
    Stop,
    Start { mode: u8, target: Option<u8> },
    Sound { enabled: bool },
    Backlight { enabled: bool },
    ChildLock { enabled: bool },
    NightLight { enabled: bool },
    NightColor { channels: Vec<u8> },
}

struct Session {
    socket: UdpSocket,
    tx_key: [u8; 16],
    rx_key: [u8; 16],
    seq: u8,
    state: KettleState,
    last_used: Instant,
}

fn frame(seq: u8, kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut packet = vec![seq, kind];
    packet.extend_from_slice(&(payload.len() as u16).to_le_bytes());
    packet.extend_from_slice(payload);
    packet
}

impl Session {
    fn connect(config: &KettleConfig, endpoint: Advertisement) -> Result<Self, String> {
        let token = decode::<16>(&config.token).ok_or("Invalid kettle token")?;
        let mut private = [0; 32];
        getrandom::fill(&mut private).map_err(|err| err.to_string())?;
        let mut public = MontgomeryPoint::mul_base_clamped(private).to_bytes();
        public.reverse();
        let mut peer = endpoint.public;
        peer.reverse();
        let mut shared = MontgomeryPoint(peer).mul_clamped(private).to_bytes();
        if shared == [0; 32] {
            return Err("Invalid Polaris public key".into());
        }
        shared.reverse();
        let digest = Sha256::digest(shared);
        let rx_key = digest[..16].try_into().unwrap();
        let tx_key = digest[16..].try_into().unwrap();
        let socket = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
        socket
            .connect(SocketAddrV4::new(endpoint.ip, endpoint.port))
            .map_err(|e| e.to_string())?;
        let mut session = Self {
            socket,
            tx_key,
            rx_key,
            seq: 0,
            state: KettleState::new(config.model_id),
            last_used: Instant::now(),
        };
        let mut encrypted = token;
        cbc::Encryptor::<Aes128>::new(&session.tx_key.into(), &session.rx_key.into())
            .encrypt_padded_mut::<NoPadding>(&mut encrypted, 16)
            .map_err(|_| "Could not encrypt kettle handshake")?;
        let mut payload = vec![HANDSHAKE];
        payload.extend_from_slice(&public);
        payload.extend_from_slice(&encrypted);
        let handshake = frame(0, CMD, &payload);
        // Wait for authenticated telemetry. A plain acknowledgement alone does not confirm pairing.
        for _ in 0..3 {
            session.send(&handshake)?;
            let deadline = Instant::now() + Duration::from_millis(850);
            while let Some((_, kind, message)) = session.receive(deadline)? {
                if kind == CMD {
                    if let [HANDSHAKE, 2, 0, major, minor, ..] = message.as_slice() {
                        session.state.firmware = format!("{major}.{minor}");
                        session.seq = 1;
                    }
                    session.state.update(&message);
                    if session.seq == 1 && session.state.mode.is_some() {
                        session.listen(Duration::from_millis(350))?;
                        return Ok(session);
                    }
                }
            }
        }
        Err("The kettle did not confirm the connection. Check its token and make sure it is on its base.".into())
    }

    fn send(&self, packet: &[u8]) -> Result<(), String> {
        self.socket
            .send(packet)
            .map(|_| ())
            .map_err(|e| format!("Kettle network error: {e}"))
    }

    fn encrypted_frame(&self, seq: u8, kind: u8, message: &[u8]) -> Vec<u8> {
        let mut key = self.tx_key;
        let mut iv = self.rx_key;
        key.rotate_left(usize::from(seq & 15));
        iv.rotate_left(usize::from(seq >> 4));
        let mut plain = vec![0; 1 + message.len() + 16];
        plain[0] = seq;
        plain[1..1 + message.len()].copy_from_slice(message);
        let encrypted = cbc::Encryptor::<Aes128>::new(&key.into(), &iv.into())
            .encrypt_padded_mut::<Pkcs7>(&mut plain, 1 + message.len())
            .unwrap();
        frame(seq, kind, encrypted)
    }

    fn receive(&self, deadline: Instant) -> Result<Option<(u8, u8, Vec<u8>)>, String> {
        let mut packet = [0; 4096];
        loop {
            let time = deadline.saturating_duration_since(Instant::now());
            if time.is_zero() {
                return Ok(None);
            }
            self.socket
                .set_read_timeout(Some(time))
                .map_err(|e| e.to_string())?;
            let size = match self.socket.recv(&mut packet) {
                Ok(size) => size,
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                    ) =>
                {
                    return Ok(None)
                }
                Err(e) => return Err(format!("Kettle network error: {e}")),
            };
            let [seq, kind, low, high, payload @ ..] = &mut packet[..size] else {
                continue;
            };
            let (seq, kind) = (*seq, *kind);
            if payload.len() != usize::from(u16::from_le_bytes([*low, *high])) {
                continue;
            }
            let mut key = self.rx_key;
            let mut iv = self.tx_key;
            key.rotate_left(usize::from(seq & 15));
            iv.rotate_left(usize::from(seq >> 4));
            let Ok([received_seq, message @ ..]) =
                cbc::Decryptor::<Aes128>::new(&key.into(), &iv.into())
                    .decrypt_padded_mut::<Pkcs7>(payload)
            else {
                continue;
            };
            if *received_seq != seq {
                continue;
            }
            if kind == CMD {
                self.send(&self.encrypted_frame(seq, ACK, &[]))?;
            }
            return Ok(Some((seq, kind, message.to_vec())));
        }
    }

    fn listen(&mut self, duration: Duration) -> Result<(), String> {
        let deadline = Instant::now() + duration;
        while let Some((_, kind, message)) = self.receive(deadline)? {
            if kind == CMD {
                self.state.update(&message);
            }
        }
        self.last_used = Instant::now();
        Ok(())
    }

    fn command(&mut self, message: &[u8]) -> Result<(), String> {
        let seq = self.seq;
        let packet = self.encrypted_frame(seq, CMD, message);
        for _ in 0..3 {
            self.send(&packet)?;
            let deadline = Instant::now() + Duration::from_millis(500);
            while let Some((response, kind, message)) = self.receive(deadline)? {
                if kind == CMD {
                    self.state.update(&message);
                } else if response == seq {
                    match kind {
                        ACK => {
                            self.seq = seq.wrapping_add(1);
                            return Ok(());
                        }
                        3 | 255 => return Err("The kettle rejected this command".into()),
                        _ => {}
                    }
                }
            }
        }
        Err("The kettle did not acknowledge the command".into())
    }

    fn apply(&mut self, action: Action) -> Result<(), String> {
        let (command, value) = match action {
            Action::Stop => (MODE, 0),
            Action::Start { mode, target } => {
                if mode == 0 || !self.state.modes.contains(&mode) {
                    return Err("Unsupported kettle heating mode".into());
                }
                if matches!(mode, 3 | 4) {
                    let temperature = target
                        .filter(|value| valid_target(*value))
                        .ok_or("Choose a temperature from 30 to 100 °C in steps of 5 °C")?;
                    self.command(&[TARGET, temperature, 0])?;
                }
                (MODE, mode)
            }
            Action::Sound { enabled } if self.state.sound.is_some() => (SOUND, u8::from(enabled)),
            Action::Backlight { enabled } if self.state.backlight.is_some() => {
                (BACKLIGHT, u8::from(enabled))
            }
            Action::ChildLock { enabled } if self.state.child_lock.is_some() => {
                (CHILD_LOCK, u8::from(enabled))
            }
            Action::NightLight { enabled } if self.state.night_light.is_some() => {
                (NIGHT_LIGHT, u8::from(enabled))
            }
            Action::NightColor { mut channels }
                if self
                    .state
                    .night_color
                    .as_ref()
                    .is_some_and(|color| color.len() == channels.len()) =>
            {
                if channels.len() == 4 {
                    // The RGB payload starts with the lighting program index.
                    channels[0] = self.state.night_color.as_ref().unwrap()[0];
                }
                let mut message = vec![NIGHT_COLOR];
                message.extend_from_slice(&channels);
                return self.command(&message);
            }
            _ => return Err("The kettle has not reported support for this setting".into()),
        };
        self.command(&[command, value])
    }
}

#[derive(Default)]
pub(crate) struct Sessions(Mutex<HashMap<String, (KettleConfig, Session)>>);

fn open(app: &AppHandle, settings: &KettleConfig) -> Result<(Advertisement, Session), String> {
    let endpoint = discover(
        app,
        |item| item.mac.eq_ignore_ascii_case(&settings.mac) && item.model_id == settings.model_id,
        true,
    )?
    .pop()
    .ok_or("Polaris kettle is offline or was not found on this Wi-Fi network")?;
    let session = Session::connect(settings, endpoint.clone())?;
    Ok((endpoint, session))
}

#[tauri::command]
pub(crate) async fn add_polaris_kettle(
    app: AppHandle,
    name: String,
    ip: Ipv4Addr,
    share: String,
) -> Result<DeviceSummary, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let endpoint = discover(&app, |item| item.ip == ip, true)?
            .pop().ok_or("No Polaris kettle answered at that IP address")?;
        let settings = KettleConfig {
            ip, token: read_token(&share, &endpoint)?, mac: endpoint.mac.clone(), model_id: endpoint.model_id,
            quick_temperatures: default_quick_temperatures(),
        };
        let sessions = app.state::<Sessions>();
        let mut sessions = sessions.0.lock().map_err(|e| e.to_string())?;
        if config::read(&app)?.devices.iter().any(|entry| matches!(&entry.settings, DeviceSettings::PolarisKettle(existing) if existing.mac.eq_ignore_ascii_case(&settings.mac))) {
            return Err("This kettle is already in Frog".into());
        }
        let session = Session::connect(&settings, endpoint)?;
        let device = DeviceEntry {
            id: Uuid::new_v4().to_string(), name: name.trim().into(),
            settings: DeviceSettings::PolarisKettle(settings.clone()),
        };
        config::update(&app, |store| {
            store.devices.push(device.clone());
            Ok(())
        })?;
        sessions.insert(device.id.clone(), (settings, session));
        Ok(DeviceSummary::from(&device))
    }).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) fn set_kettle_quick_temperatures(
    app: AppHandle,
    device_id: String,
    temperatures: Vec<u8>,
) -> Result<(), String> {
    let temperatures = quick_temperature_pair(&temperatures)?;
    config::update(&app, |store| {
        let DeviceSettings::PolarisKettle(settings) = &mut store.device_mut(&device_id)?.settings else {
            return Err("Selected device is not a Polaris kettle".into());
        };
        settings.quick_temperatures = temperatures;
        Ok(())
    })
}

#[tauri::command]
pub(crate) async fn polaris_kettle(
    app: AppHandle,
    device_id: String,
    action: Option<Action>,
) -> Result<KettleState, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let store = config::read(&app)?;
        let DeviceSettings::PolarisKettle(settings) = &store.device(&device_id)?.settings else {
            return Err("Selected device is not a Polaris kettle".into());
        };
        let sessions = app.state::<Sessions>();
        let mut sessions = sessions.0.lock().map_err(|e| e.to_string())?;
        sessions.retain(|id, _| store.devices.iter().any(|device| &device.id == id));
        let mut session = match sessions.remove(&device_id) {
            Some((saved, mut session))
                if saved.same_connection(settings) && session.last_used.elapsed() < Duration::from_secs(10) =>
            {
                // Check liveness before sending a write. Reconnect if the kettle returned to its base.
                if session.command(&[PING]).is_ok() {
                    session
                } else {
                    open(&app, settings)?.1
                }
            }
            _ => open(&app, settings)?.1,
        };
        if let Some(action) = action {
            session.apply(action)?;
        }
        session.listen(Duration::from_millis(250))?;
        let state = session.state.clone();
        sessions.insert(device_id, (settings.clone(), session));
        Ok(state)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a Polaris kettle on the local network"]
    fn live_discovery() {
        for device in browse(|_| true, false).unwrap() {
            println!("{} {}", device.ip, name(device.model_id));
        }
    }

    #[test]
    #[ignore = "requires a local kettle and FROG_KETTLE_SHARE"]
    fn live_status() {
        let share = std::env::var("FROG_KETTLE_SHARE").expect("Provide the kettle share link");
        let mut endpoints = browse(|device| read_token(&share, device).is_ok(), true).unwrap();
        let endpoint = endpoints
            .pop()
            .expect("The kettle did not advertise on this network");
        let settings = KettleConfig {
            ip: endpoint.ip,
            mac: endpoint.mac.clone(),
            model_id: endpoint.model_id,
            token: read_token(&share, &endpoint).unwrap(),
            quick_temperatures: default_quick_temperatures(),
        };
        let mut session = Session::connect(&settings, endpoint).unwrap();
        session.command(&[PING]).unwrap();
        if let Some(enabled) = session.state.sound {
            session.apply(Action::Sound { enabled }).unwrap();
        }
        if let Some(channels) = session.state.night_color.clone() {
            session.apply(Action::NightColor { channels }).unwrap();
        }
        assert!(session.state.mode.is_some());
        println!("{}", serde_json::to_string(&session.state).unwrap());
    }
}
