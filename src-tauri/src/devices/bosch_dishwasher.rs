use crate::config::{self, DeviceEntry, DeviceSettings, DeviceSummary};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use openssl::ssl::{Ssl, SslContextBuilder, SslMethod, SslStream, SslVersion};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    net::{Ipv4Addr, SocketAddr, TcpStream},
    path::Path,
    sync::OnceLock,
    time::{Duration, Instant},
};
use tungstenite::{client::client, Message, WebSocket};
use uuid::Uuid;
use zeroize::Zeroizing;

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BoschConfig {
    pub(crate) ip: Ipv4Addr,
    identifier: String,
    key: String,
    key_type: String,
    #[serde(deserialize_with = "deserialize_profile")]
    profile: Profile,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) quick_programs: Option<[u32; 2]>,
}

#[derive(Clone, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Profile {
    full_option_set: bool,
    features: BTreeMap<String, Feature>,
}

#[derive(Clone, Deserialize, PartialEq, Serialize)]
struct Feature {
    name: String,
    key: String,
    kind: String,
    available: Option<bool>,
    execution: Option<String>,
    values: Option<BTreeMap<String, String>>,
}

const BUNDLED_PROFILE_ID: &str = "bosch-dishwasher-v1";

fn bundled_profile() -> &'static Profile {
    static PROFILE: OnceLock<Profile> = OnceLock::new();
    PROFILE.get_or_init(|| {
        serde_json::from_str(include_str!("../../../docs/home-connect/bosch-dishwasher-catalog.json"))
            .expect("Bundled Bosch dishwasher catalog must be valid")
    })
}

fn deserialize_profile<'de, D>(deserializer: D) -> Result<Profile, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum StoredProfile {
        Reference(String),
        Inline(Profile),
    }

    match StoredProfile::deserialize(deserializer)? {
        StoredProfile::Reference(id) if id == BUNDLED_PROFILE_ID => Ok(bundled_profile().clone()),
        StoredProfile::Reference(_) => Err(serde::de::Error::custom("Unknown Bosch dishwasher catalog")),
        StoredProfile::Inline(profile) => Ok(profile),
    }
}

impl BoschConfig {
    pub(crate) fn bundled_profile_id(&self) -> Option<&'static str> {
        (self.profile == *bundled_profile()).then_some(BUNDLED_PROFILE_ID)
    }

    fn key_bytes(&self) -> Result<Zeroizing<Vec<u8>>, String> {
        URL_SAFE_NO_PAD
            .decode(self.key.trim_end_matches('='))
            .ok()
            .filter(|key| (16..=64).contains(&key.len()))
            .map(Zeroizing::new)
            .ok_or_else(|| "Invalid Home Connect appliance key".into())
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        if !self.ip.is_private() && !self.ip.is_link_local() {
            return Err("Enter the dishwasher's private IPv4 address".into());
        }
        if self.key_type != "tls" {
            return Err("This integration requires a Home Connect TLS appliance profile".into());
        }
        if self.identifier.trim().is_empty()
            || !self
                .profile
                .features
                .values()
                .any(|feature| feature.name.contains("Dishwasher.") && feature.kind == "program")
        {
            return Err("Import a Home Connect dishwasher profile".into());
        }
        self.key_bytes()?;
        Ok(())
    }
}

type Socket = WebSocket<SslStream<TcpStream>>;
const IO_TIMEOUT: Duration = Duration::from_secs(4);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(8);

struct Session {
    socket: Socket,
    id: u64,
    next_message: u64,
}

impl Session {
    fn connect(settings: &BoschConfig) -> Result<Self, String> {
        let mut tls = SslContextBuilder::new(SslMethod::tls_client()).map_err(|e| e.to_string())?;
        tls.set_min_proto_version(Some(SslVersion::TLS1_2))
            .map_err(|e| e.to_string())?;
        tls.set_max_proto_version(Some(SslVersion::TLS1_2))
            .map_err(|e| e.to_string())?;
        // This suite authenticates both endpoints with the appliance's pre-shared key.
        tls.set_cipher_list("ECDHE-PSK-CHACHA20-POLY1305")
            .map_err(|e| e.to_string())?;
        let key = settings.key_bytes()?;
        tls.set_psk_client_callback(move |_, _, identity, psk| {
            let client = b"Client_identity\0";
            if identity.len() < client.len() || psk.len() < key.len() {
                return Ok(0);
            }
            identity[..client.len()].copy_from_slice(client);
            psk[..key.len()].copy_from_slice(&key);
            Ok(key.len())
        });
        let tcp = TcpStream::connect_timeout(&SocketAddr::from((settings.ip, 443)), IO_TIMEOUT)
            .map_err(|e| format!("Dishwasher is unreachable: {e}"))?;
        tcp.set_read_timeout(Some(IO_TIMEOUT))
            .map_err(|e| e.to_string())?;
        tcp.set_write_timeout(Some(IO_TIMEOUT))
            .map_err(|e| e.to_string())?;
        let ssl = Ssl::new(&tls.build()).map_err(|e| e.to_string())?;
        let stream = ssl.connect(tcp).map_err(|_| {
            "Dishwasher rejected the local TLS connection. Check its address and profile."
        })?;
        let (socket, _) = client(format!("wss://{}/homeconnect", settings.ip), stream)
            .map_err(|_| "Dishwasher did not open a Home Connect session")?;
        let mut session = Self {
            socket,
            id: 0,
            next_message: 1,
        };
        let initial = session.read_until(|message| {
            message["resource"] == "/ei/initialValues" && message["action"] == "POST"
        })?;
        session.id = initial["sID"]
            .as_u64()
            .ok_or("Dishwasher returned an invalid session ID")?;
        session.next_message = initial["data"][0]["edMsgID"].as_u64().unwrap_or(1);
        session.send(json!({
            "sID": session.id, "msgID": initial["msgID"], "resource": "/ei/initialValues",
            "version": 1, "action": "RESPONSE",
            "data": [{"deviceType": "Application", "deviceName": "Frog", "deviceID": "46726f67"}],
        }))?;
        session.send_request("/ci/services", 1, "GET", None)?;
        session.send_request("/ei/deviceReady", 2, "NOTIFY", None)?;
        Ok(session)
    }

    fn read_until(&mut self, accept: impl Fn(&Value) -> bool) -> Result<Value, String> {
        let deadline = Instant::now() + REQUEST_TIMEOUT;
        while Instant::now() < deadline {
            let frame = self
                .socket
                .read()
                .map_err(|_| "Dishwasher stopped responding")?;
            match frame {
                Message::Text(frame) => {
                    let message: Value = serde_json::from_str(&frame)
                        .map_err(|_| "Dishwasher returned an invalid message")?;
                    if accept(&message) {
                        return Ok(message);
                    }
                }
                Message::Close(_) => return Err("Dishwasher closed the local session".into()),
                Message::Ping(_) => self
                    .socket
                    .flush()
                    .map_err(|_| "Dishwasher stopped responding")?,
                _ => {}
            }
        }
        Err("Dishwasher response timed out".into())
    }

    fn send(&mut self, message: Value) -> Result<(), String> {
        self.socket
            .send(Message::Text(message.to_string().into()))
            .map_err(|_| "Could not send the request to the dishwasher".into())
    }

    fn send_request(
        &mut self,
        path: &str,
        version: u32,
        method: &str,
        data: Option<Value>,
    ) -> Result<u64, String> {
        let msg_id = self.next_message;
        self.next_message += 1;
        let mut message = json!({
            "sID": self.id, "msgID": msg_id, "resource": path, "version": version, "action": method,
        });
        if let Some(data) = data {
            message["data"] = data;
        }
        self.send(message)?;
        Ok(msg_id)
    }

    fn request(&mut self, path: &str, method: &str, data: Option<Value>) -> Result<Value, String> {
        let msg_id = self.send_request(path, 1, method, data)?;
        let response = self
            .read_until(|message| message["msgID"] == msg_id && message["action"] == "RESPONSE")?;
        if let Some(code) = response["code"].as_i64().filter(|code| *code != 0) {
            return Err(format!("Dishwasher declined the request (code {code})"));
        }
        Ok(response["data"].clone())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.socket.close(None);
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Status {
    fields: BTreeMap<String, Value>,
    programs: Vec<Program>,
    can_stop: bool,
}

#[derive(Serialize)]
struct Program {
    uid: u32,
    name: String,
}

fn short_name(feature: &Feature) -> &str {
    feature.name.rsplit('.').next().unwrap_or(&feature.name)
}

fn can_start(profile: &Profile, feature: &Feature) -> bool {
    !profile.full_option_set
        && feature.kind == "program"
        && feature.available != Some(false)
        && feature.execution.as_deref() != Some("selectOnly")
        && !feature.name.contains(".Favorite.")
}

fn has_program(profile: &Profile, uid: u32) -> bool {
    profile
        .features
        .get(&uid.to_string())
        .is_some_and(|feature| can_start(profile, feature))
}

pub(crate) fn set_quick_programs(
    path: &Path,
    id: &str,
    programs: [u32; 2],
) -> Result<DeviceSummary, String> {
    config::update_file(path, |config| {
        let device = config.device_mut(id)?;
        let DeviceSettings::BoschDishwasher(settings) = &mut device.settings else {
            return Err("This device is not a Bosch dishwasher".into());
        };
        if programs[0] == programs[1]
            || !programs
                .iter()
                .all(|&uid| has_program(&settings.profile, uid))
        {
            return Err("Choose two different supported programs".into());
        }
        settings.quick_programs = Some(programs);
        Ok(DeviceSummary::from(&*device))
    })
}

fn stop_uid(profile: &Profile) -> Option<u32> {
    profile.features.iter().find_map(|(uid, feature)| {
        (feature.kind == "command"
            && short_name(feature) == "AbortProgram"
            && feature.available != Some(false))
        .then(|| uid.parse().ok())
        .flatten()
    })
}

fn read_status(session: &mut Session, profile: &Profile) -> Result<Status, String> {
    let data = session.request("/ro/allMandatoryValues", "GET", None)?;
    let updates = data
        .as_array()
        .filter(|items| !items.is_empty())
        .ok_or("Dishwasher did not report any status values")?;
    let mut fields = BTreeMap::new();
    for item in updates {
        let Some(uid) = item["uid"].as_u64() else {
            continue;
        };
        let Some(feature) = profile.features.get(&uid.to_string()) else {
            continue;
        };
        if !matches!(
            short_name(feature),
            "OperationState"
                | "DoorState"
                | "PowerState"
                | "RemoteControlActive"
                | "RemoteControlStartAllowed"
                | "RemainingProgramTime"
                | "ProgramProgress"
                | "ProgramPhase"
                | "SelectedProgram"
                | "ActiveProgram"
                | "RemainingProgramTimeIsEstimated"
                | "VarioSpeedPlus"
                | "SilenceOnDemand"
                | "SilenceOnDemandRemainingTime"
        ) {
            continue;
        }
        let raw = &item["value"];
        let enum_key = raw
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| raw.to_string());
        let decoded = feature
            .values
            .as_ref()
            .and_then(|values| values.get(&enum_key))
            .map(|name| json!(name.rsplit('.').next().unwrap_or(name)))
            .or_else(|| {
                if matches!(short_name(feature), "SelectedProgram" | "ActiveProgram") {
                    profile
                        .features
                        .get(&enum_key)
                        .filter(|entry| entry.kind == "program")
                        .map(|entry| json!(short_name(entry)))
                } else {
                    None
                }
            })
            .unwrap_or_else(|| raw.clone());
        fields.insert(feature.key.clone(), decoded);
    }
    let programs = profile
        .features
        .iter()
        .filter_map(|(uid, feature)| {
            if !can_start(profile, feature) {
                return None;
            }
            Some(Program {
                uid: uid.parse().ok()?,
                name: short_name(feature).into(),
            })
        })
        .collect();
    Ok(Status {
        fields,
        programs,
        can_stop: stop_uid(profile).is_some(),
    })
}

fn settings(path: &Path, id: &str) -> Result<BoschConfig, String> {
    match &config::read_file(path)?.device(id)?.settings {
        DeviceSettings::BoschDishwasher(settings) => Ok(settings.clone()),
        _ => Err("This device is not a Bosch dishwasher".into()),
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Action {
    Start { program: u32 },
    Stop,
    SetOption { uid: u32, value: bool },
}

pub(crate) fn operate(
    path: &Path,
    id: &str,
    action: Option<Action>,
) -> Result<Option<Status>, String> {
    let settings = settings(path, id)?;
    let mut session = Session::connect(&settings)?;
    match action {
        Some(Action::Start { program }) => {
            if !has_program(&settings.profile, program) {
                return Err("This program cannot be started with the saved profile".into());
            }
            session.request(
                "/ro/activeProgram",
                "POST",
                Some(json!([{ "program": program }])),
            )?;
        }
        Some(Action::Stop) => {
            let uid = stop_uid(&settings.profile).ok_or("This profile does not advertise Stop")?;
            session.request(
                "/ro/values",
                "POST",
                Some(json!([{ "uid": uid, "value": true }])),
            )?;
        }
        Some(Action::SetOption { uid, value }) => {
            let feature = settings.profile.features.get(&uid.to_string())
                .ok_or("This option is not advertised by the saved profile")?;
            if feature.available == Some(false)
                || !matches!(feature.kind.as_str(), "option" | "setting")
                || !matches!(short_name(feature), "VarioSpeedPlus" | "SilenceOnDemand") {
                return Err("This dishwasher option cannot be changed while running".into());
            }
            session.request("/ro/values", "POST", Some(json!([{ "uid": uid, "value": value }])))?;
        }
        None => return read_status(&mut session, &settings.profile).map(Some),
    }
    Ok(None)
}

pub(crate) fn save(
    path: &Path,
    id: Option<String>,
    name: String,
    address: String,
    profile: Option<String>,
) -> Result<DeviceSummary, String> {
    let ip = address
        .trim()
        .parse()
        .map_err(|_| "Enter a valid IPv4 address")?;
    let mut settings = match profile.filter(|profile| !profile.trim().is_empty()) {
        Some(source) => {
            let mut value: Value =
                serde_json::from_str(&source).map_err(|_| "Invalid Home Connect profile JSON")?;
            let profile = value
                .as_object_mut()
                .ok_or("Invalid Home Connect profile JSON")?;
            profile.insert("ip".into(), json!(ip));
            serde_json::from_value::<BoschConfig>(value)
                .map_err(|_| "Invalid Home Connect profile JSON")?
        }
        None => self::settings(
            path,
            id.as_deref()
                .ok_or("Choose a Home Connect profile JSON file")?,
        )?,
    };
    settings.ip = ip;
    settings.validate()?;
    if id.is_none() {
        read_status(&mut Session::connect(&settings)?, &settings.profile)?;
    }
    config::update_file(path, |config| {
        if config.devices.iter().any(|device| {
            Some(device.id.as_str()) != id.as_deref()
                && matches!(&device.settings, DeviceSettings::BoschDishwasher(existing)
                if existing.identifier == settings.identifier || existing.ip == settings.ip)
        }) {
            return Err("This dishwasher is already in Frog".into());
        }
        if let Some(id) = id.as_deref() {
            let DeviceSettings::BoschDishwasher(previous) = &config.device(id)?.settings else {
                return Err("This device is not a Bosch dishwasher".into());
            };
            settings.quick_programs = previous.quick_programs.filter(|programs| {
                programs
                    .iter()
                    .all(|&uid| has_program(&settings.profile, uid))
            });
        } else {
            settings.quick_programs = None;
        }
        let entry = DeviceEntry {
            id: id.clone().unwrap_or_else(|| Uuid::new_v4().to_string()),
            name: name.trim().into(),
            settings: DeviceSettings::BoschDishwasher(settings),
        };
        let summary = DeviceSummary::from(&entry);
        if let Some(id) = id {
            *config.device_mut(&id)? = entry;
        } else {
            config.devices.push(entry);
        }
        Ok(summary)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_programs_persist_without_requiring_a_live_connection() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("frog.toml");
        let id = "f4b8ee40-f016-428a-86ed-e5ac09a46382";
        std::fs::write(
            &path,
            format!(
                r#"
version = 1
[[devices]]
id = "{id}"
name = "Test dishwasher"

[devices.settings]
type = "bosch_dishwasher"
ip = "192.168.1.140"
identifier = "test-dishwasher"
key = "AAAAAAAAAAAAAAAAAAAAAA"
keyType = "tls"

[devices.settings.profile]
fullOptionSet = false

[devices.settings.profile.features.1]
name = "Dishwasher.Program.Eco50"
kind = "program"
key = "eco50"

[devices.settings.profile.features.2]
name = "Dishwasher.Program.Auto2"
kind = "program"
key = "auto2"
"#
            ),
        )
        .unwrap();

        assert_eq!(settings(&path, id).unwrap().quick_programs, None);
        assert!(set_quick_programs(&path, id, [1, 1]).is_err());
        assert!(set_quick_programs(&path, id, [1, 3]).is_err());
        let device = set_quick_programs(&path, id, [2, 1]).unwrap();
        assert_eq!(
            serde_json::to_value(device).unwrap()["quick_programs"],
            json!([2, 1])
        );
        assert_eq!(settings(&path, id).unwrap().quick_programs, Some([2, 1]));
    }
}

