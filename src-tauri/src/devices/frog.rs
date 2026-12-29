use crate::{
    config::{self, DeviceEntry, DeviceSettings, DeviceSummary},
    frog_api::{
        self,
        client::{validate_token, PeerClient},
        HostState,
    },
};
use serde::{Deserialize, Serialize};
use std::{
    net::{IpAddr, Ipv4Addr},
    path::Path,
};
use tauri::AppHandle;
use uuid::Uuid;

use super::power::{self, PowerAction, PowerResult};

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FrogConfig {
    pub host: String,
    pub port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peer_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay_peer_id: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub token: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<PowerAction>,
    #[serde(flatten)]
    pub wake: WakeSettings,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct WakeSettings {
    pub mac: String,
    pub broadcast: Ipv4Addr,
}

#[derive(Serialize)]
pub(crate) struct FrogSettings {
    host: String,
    port: u16,
    has_token: bool,
    relay_peer_id: Option<String>,
    #[serde(flatten)]
    wake: WakeSettings,
}

#[derive(Deserialize)]
pub(crate) struct FrogSettingsInput {
    host: String,
    port: u16,
    token: String,
    #[serde(default)]
    relay_peer_id: Option<String>,
    #[serde(flatten)]
    wake: WakeSettings,
}

impl FrogConfig {
    pub(crate) fn validate(&self) -> Result<(), String> {
        let host = self.host.as_str();
        if host.parse::<IpAddr>().is_err()
            && (host.is_empty()
                || host.len() > 253
                || !host.trim_end_matches('.').split('.').all(|label| {
                    !label.is_empty()
                        && label.len() <= 63
                        && label
                            .bytes()
                            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
                }))
        {
            return Err("Enter a hostname or IP address".into());
        }
        if self.port == 0 {
            return Err("Enter a port from 1 to 65535".into());
        }
        if !self.wake.mac.is_empty() {
            power::mac_bytes(&self.wake.mac)?;
            if self.wake.broadcast.is_unspecified() || self.wake.broadcast.is_multicast() {
                return Err("Enter a valid IPv4 broadcast address".into());
            }
        }
        if !self.token.is_empty() {
            validate_token(&self.token)?;
        }
        if let Some(peer) = &self.relay_peer_id {
            peer.parse::<libp2p::PeerId>()
                .map_err(|_| "Invalid Frog relay peer ID")?;
        }
        Ok(())
    }

    pub(crate) fn can_wake(&self) -> bool {
        !self.wake.mac.is_empty()
    }

    fn connection(&self, config_path: &Path) -> Result<(Self, bool), String> {
        let (id, token) = frog_api::server::local_identity(config_path)?;
        let local = self.peer_id == Some(id);
        let mut connection = self.clone();
        if local {
            connection.host = "127.0.0.1".into();
            connection.port = frog_api::PORT;
            connection.token = token;
            connection.relay_peer_id = None;
        }
        Ok((connection, local))
    }

    pub(crate) async fn state(&self, config_path: &Path) -> Result<FrogStatus, String> {
        let (connection, local) = self.connection(config_path)?;
        let state = PeerClient::new(&connection)?.state().await?;
        Ok(FrogStatus {
            local,
            state,
            can_wake: !local && self.can_wake(),
        })
    }

    pub(crate) async fn run_power(
        &self,
        config_path: &Path,
        action: PowerAction,
    ) -> Result<PowerResult, String> {
        let (connection, local) = self.connection(config_path)?;
        if action == PowerAction::Wake {
            if local {
                return Err("Wake-on-LAN must be sent from another device".into());
            }
            power::wake(&self.wake.mac, self.wake.broadcast)?;
            return Ok(PowerResult::WakeSent);
        }
        PeerClient::new(&connection)?.power(action).await
    }
}

fn load(app: &AppHandle, id: &str) -> Result<FrogConfig, String> {
    match &config::read(app)?.device(id)?.settings {
        DeviceSettings::Frog(peer) => Ok(peer.clone()),
        _ => Err("Selected device is not a Frog peer".into()),
    }
}

fn load_path(path: &Path, id: &str) -> Result<FrogConfig, String> {
    match &config::read_file(path)?.device(id)?.settings {
        DeviceSettings::Frog(peer) => Ok(peer.clone()),
        _ => Err("Selected device is not a Frog peer".into()),
    }
}

#[tauri::command]
pub(crate) fn get_frog_settings(app: AppHandle, device_id: String) -> Result<FrogSettings, String> {
    let peer = load(&app, &device_id)?;
    Ok(FrogSettings {
        host: peer.host,
        port: peer.port,
        has_token: !peer.token.is_empty(),
        relay_peer_id: peer.relay_peer_id,
        wake: peer.wake,
    })
}

#[tauri::command]
pub(crate) async fn save_frog(
    app: AppHandle,
    device_id: Option<String>,
    name: String,
    settings: FrogSettingsInput,
) -> Result<DeviceSummary, String> {
    let name = name.trim().to_owned();
    if name.is_empty() || name.len() > 80 {
        return Err("Device name must be 1 to 80 characters".into());
    }
    let previous = device_id.as_deref().map(|id| load(&app, id)).transpose()?;
    let token = settings.token.trim();
    let mut peer = FrogConfig {
        host: settings.host.trim().into(),
        port: settings.port,
        peer_id: previous.as_ref().and_then(|peer| peer.peer_id),
        relay_peer_id: settings
            .relay_peer_id
            .map(|id| id.trim().to_owned())
            .filter(|id| !id.is_empty()),
        token: if token.is_empty() {
            previous
                .as_ref()
                .map(|peer| peer.token.clone())
                .unwrap_or_default()
        } else {
            token.into()
        },
        actions: previous
            .as_ref()
            .map(|peer| peer.actions.clone())
            .unwrap_or_default(),
        wake: WakeSettings {
            mac: settings.wake.mac.trim().into(),
            broadcast: settings.wake.broadcast,
        },
    };
    peer.validate()?;
    if previous.is_none() {
        let client = PeerClient::new(&peer)?;
        let identity = client.identify().await?;
        let state = client.state().await?;
        if state.peer_id != identity.id {
            return Err("Frog changed identity during the connection check".into());
        }
        peer.peer_id = Some(identity.id);
        if peer.relay_peer_id.is_some() && identity.relay_peer_id != peer.relay_peer_id {
            return Err("The relay peer ID belongs to another Frog instance".into());
        }
        peer.relay_peer_id = identity.relay_peer_id;
        peer.actions = state.actions;
    }
    config::update(&app, |store| {
        if store.devices.iter().any(|device| {
            Some(device.id.as_str()) != device_id.as_deref()
                && matches!(&device.settings, DeviceSettings::Frog(existing) if peer.peer_id.is_some() && existing.peer_id == peer.peer_id)
        }) {
            return Err("This Frog instance is already in Devices".into());
        }
        if let Some(id) = device_id {
            let device = store.device_mut(&id)?;
            if !matches!(&device.settings, DeviceSettings::Frog(current) if Some(current) == previous.as_ref())
            {
                return Err("Frog settings changed. Reopen the device and try again".into());
            }
            device.name = name;
            device.settings = DeviceSettings::Frog(peer);
            return Ok(DeviceSummary::from(&*device));
        }
        let device = DeviceEntry {
            id: Uuid::new_v4().to_string(),
            name,
            settings: DeviceSettings::Frog(peer),
        };
        let summary = DeviceSummary::from(&device);
        store.devices.push(device);
        Ok(summary)
    })
}

#[derive(Serialize)]
pub(crate) struct FrogStatus {
    pub local: bool,
    pub can_wake: bool,
    #[serde(flatten)]
    pub state: HostState,
}

#[tauri::command]
pub(crate) async fn frog_peer_state(
    app: AppHandle,
    device_id: String,
) -> Result<FrogStatus, String> {
    let path = config::path(&app)?;
    state_at(&path, &device_id).await
}

pub(crate) async fn state_at(path: &Path, device_id: &str) -> Result<FrogStatus, String> {
    let peer = load_path(path, device_id)?;
    let state = peer.state(path).await?;
    Ok(state)
}

#[tauri::command]
pub(crate) async fn frog_peer_power(
    app: AppHandle,
    device_id: String,
    action: PowerAction,
) -> Result<PowerResult, String> {
    let path = config::path(&app)?;
    power_at(&path, &device_id, action).await
}

pub(crate) async fn power_at(
    path: &Path,
    device_id: &str,
    action: PowerAction,
) -> Result<PowerResult, String> {
    load_path(path, device_id)?.run_power(path, action).await
}
