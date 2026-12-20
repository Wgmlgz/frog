mod battery;
pub(crate) mod client;
mod credentials;
pub(crate) mod operations;
pub(crate) mod relay;
pub(crate) mod server;
mod sync;

use crate::{
    config::{self, DeviceExecutorMode, DeviceSettings},
    devices::{
        bedside_lamp,
        power::{self, PowerAction},
    },
};
use hyper::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::sync::Semaphore;
use uuid::Uuid;

#[cfg(target_os = "windows")]
pub(crate) use server::run_background;
pub(crate) use server::{start, ApiState};

pub(crate) const PORT: u16 = 47921;

#[derive(Deserialize, Serialize)]
pub(crate) struct PeerInfo {
    pub id: Uuid,
    pub api_version: u8,
    pub os: String,
    pub capabilities: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay_peer_id: Option<String>,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct HostState {
    pub peer_id: Uuid,
    pub online: bool,
    pub os: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub battery: Option<battery::Battery>,
    pub actions: Vec<PowerAction>,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Action {
    Sleep,
    Shutdown,
    Restart,
    Wake,
    SetLampPower { on: bool },
    SetLampBrightness { brightness: u8 },
    SetLampTemperature { temperature: u16 },
    SetLampRgb { rgb: u32 },
}

impl Action {
    fn power(&self) -> Option<PowerAction> {
        match self {
            Self::Sleep => Some(PowerAction::Sleep),
            Self::Shutdown => Some(PowerAction::Shutdown),
            Self::Restart => Some(PowerAction::Restart),
            Self::Wake => Some(PowerAction::Wake),
            Self::SetLampPower { .. } | Self::SetLampBrightness { .. } | Self::SetLampTemperature { .. }
            | Self::SetLampRgb { .. } => None,
        }
    }

    pub fn from_power(action: PowerAction) -> Self {
        match action {
            PowerAction::Sleep => Self::Sleep,
            PowerAction::Shutdown => Self::Shutdown,
            PowerAction::Restart => Self::Restart,
            PowerAction::Wake => Self::Wake,
        }
    }
}

const LOCAL_POWER: &[PowerAction] = &[
    PowerAction::Sleep,
    PowerAction::Shutdown,
    PowerAction::Restart,
];
const LAMP_ACTIONS: &[&str] = &["set_lamp_power", "set_lamp_brightness", "set_lamp_temperature", "set_lamp_rgb"];

fn local_actions() -> Vec<PowerAction> {
    if power::local_os().is_some() {
        LOCAL_POWER.to_vec()
    } else {
        Vec::new()
    }
}

#[derive(Serialize)]
struct Device {
    id: String,
    name: String,
    #[serde(rename = "type")]
    kind: &'static str,
    state: bool,
    actions: Vec<&'static str>,
}

impl Device {
    fn local_host(headless: bool) -> Self {
        Self {
            id: "self".into(),
            name: "This device".into(),
            kind: "frog",
            state: true,
            actions: if headless { Vec::new() } else { local_actions().into_iter().map(PowerAction::name).collect() },
        }
    }

    fn configured(device: config::DeviceEntry) -> Self {
        let (state, mut actions) = match &device.settings {
            DeviceSettings::Frog(peer) => (
                true,
                peer.actions
                    .iter()
                    .copied()
                    .filter(|action| *action != PowerAction::Wake)
                    .map(PowerAction::name)
                    .collect(),
            ),
            DeviceSettings::BedsideLamp(_) | DeviceSettings::ColorBulb(_) => {
                (true, LAMP_ACTIONS.to_vec())
            }
            other => (true, operations::device_actions(other.kind()).to_vec()),
        };
        if matches!(&device.settings, DeviceSettings::Frog(peer) if peer.can_wake()) {
            actions.push("wake");
        }
        Self {
            id: device.id,
            name: device.name,
            kind: device.settings.kind(),
            state,
            actions,
        }
    }
}

#[derive(Debug)]
struct ApiError(StatusCode, String);

type ApiResult<T> = Result<T, ApiError>;

fn internal(error: impl ToString) -> ApiError {
    eprintln!("Frog API: {}", error.to_string());
    ApiError(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Frog could not read its local settings".into(),
    )
}

fn device_error(error: String) -> ApiError {
    ApiError(StatusCode::BAD_GATEWAY, error)
}

struct Controller {
    config_path: PathBuf,
    power: Arc<Semaphore>,
    battery: battery::Source,
    media: Arc<crate::devices::gate_media::Media>,
    app: Option<tauri::AppHandle>,
    headless: bool,
}

#[derive(Clone, Copy)]
struct Executor {
    id: Uuid,
    route: Option<client::Route>,
}

impl From<Uuid> for Executor {
    fn from(id: Uuid) -> Self {
        Self { id, route: None }
    }
}

async fn configured_executor(config: &config::AppConfig, local: Uuid) -> Option<Executor> {
    let id = config.device_executor.filter(|id| *id != local)?;
    match config.device_executor_mode {
        DeviceExecutorMode::Always => Some(id.into()),
        DeviceExecutorMode::Never => None,
        DeviceExecutorMode::RelayOnly => {
            if !relay::available().await {
                return None;
            }
            let peer = client::PeerClient::new(peer_for(config, id).ok()?).ok()?;
            match peer.route().await.ok()? {
                client::Route::Direct => None,
                route @ client::Route::Relay => Some(Executor { id, route: Some(route) }),
            }
        }
    }
}

impl Controller {
    fn settings(&self) -> ApiResult<config::AppConfig> {
        match config::read_file_if_present(&self.config_path).map_err(internal)? {
            Some(settings) => Ok(settings),
            None => Ok(config::AppConfig::default()),
        }
    }

    fn devices(&self) -> ApiResult<Vec<Device>> {
        let mut devices = vec![Device::local_host(self.headless)];
        devices.extend(self.settings()?.devices.into_iter().map(Device::configured));
        Ok(devices)
    }

    async fn device_target(config: &config::AppConfig, id: &str, local: Uuid) -> ApiResult<Option<Executor>> {
        if id == "self" {
            return Ok(None);
        }
        let device = config.device(id).map_err(|error| ApiError(StatusCode::NOT_FOUND, error))?;
        Ok(match device.settings {
            DeviceSettings::Frog(_) | DeviceSettings::Gate(_) => None,
            _ => configured_executor(config, local).await,
        })
    }

    fn remote_device(&self, id: &str, peer_id: Uuid) -> ApiResult<Option<DeviceSettings>> {
        if id == "self" {
            return Ok(None);
        }
        let settings = self
            .settings()?
            .devices
            .into_iter()
            .find(|device| device.id == id)
            .map(|device| device.settings)
            .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "Device not found".into()))?;
        if matches!(&settings, DeviceSettings::Frog(peer) if peer.peer_id == Some(peer_id)) {
            return Ok(None);
        }
        Ok(Some(settings))
    }

    async fn state(&self, id: &str, peer_id: Uuid) -> ApiResult<Value> {
        let Some(device) = self.remote_device(id, peer_id)? else {
            return Ok(json!(HostState {
                peer_id,
                os: std::env::consts::OS.into(),
                online: true,
                battery: self.battery.read().await,
                actions: if self.headless { Vec::new() } else { local_actions() },
            }));
        };
        match device {
            DeviceSettings::Frog(peer) => {
                let state = peer.state(&self.config_path).await.map_err(device_error)?;
                Ok(json!(state))
            }
            DeviceSettings::BedsideLamp(lamp) | DeviceSettings::ColorBulb(lamp) => {
                let state = tokio::task::spawn_blocking(move || bedside_lamp::read_state(&lamp))
                    .await
                    .map_err(internal)?
                    .map_err(device_error)?;
                Ok(json!(state))
            }
            other => operations::device_state(self, peer_id, id, other.kind()).await,
        }
    }

    async fn action(&self, id: &str, action: Action, peer_id: Uuid) -> ApiResult<Value> {
        let unsupported = || {
            ApiError(
                StatusCode::UNPROCESSABLE_ENTITY,
                "Action is unavailable for this device".into(),
            )
        };
        let Some(device) = self.remote_device(id, peer_id)? else {
            if self.headless {
                return Err(unsupported());
            }
            let os = power::local_os().ok_or_else(unsupported)?;
            let power = action
                .power()
                .filter(|action| !matches!(action, PowerAction::Wake))
                .ok_or_else(unsupported)?;
            let permit = Arc::clone(&self.power).try_acquire_owned().map_err(|_| {
                ApiError(
                    StatusCode::CONFLICT,
                    "A power command is already running".into(),
                )
            })?;
            // Keep the lock if the machine drops the HTTP connection during the transition.
            let result = tokio::spawn(async move {
                let _permit = permit;
                power::local_power(os, power).await
            })
            .await
            .map_err(internal)?
            .map_err(device_error)?;
            return Ok(json!({ "result": result }));
        };
        match device {
            DeviceSettings::Frog(peer) => {
                let power = action.power().ok_or_else(unsupported)?;
                let result = peer
                    .run_power(&self.config_path, power)
                    .await
                    .map_err(device_error)?;
                Ok(json!({ "result": result }))
            }
            DeviceSettings::BedsideLamp(_) | DeviceSettings::ColorBulb(_) => {
                let id = id.to_owned();
                let path = self.config_path.clone();
                let state = tokio::task::spawn_blocking(move || match action {
                    Action::SetLampPower { on } => bedside_lamp::set_power_preserving_brightness(&path, &id, on),
                    Action::SetLampBrightness { brightness } => bedside_lamp::set_brightness(&path, &id, brightness),
                    Action::SetLampTemperature { temperature } => bedside_lamp::set_temperature(&path, &id, temperature),
                    Action::SetLampRgb { rgb } => bedside_lamp::set_rgb(&path, &id, rgb),
                    _ => Err("Action is unavailable for this device".into()),
                })
                .await
                .map_err(internal)?
                .map_err(device_error)?;
                Ok(json!(state))
            }
            _ => Err(unsupported()),
        }
    }
}

fn peer_for(config: &config::AppConfig, id: Uuid) -> Result<&crate::devices::frog::FrogConfig, String> {
    config.devices.iter().find_map(|device| match &device.settings {
        DeviceSettings::Frog(peer) if peer.peer_id == Some(id) && !peer.token.is_empty() => Some(peer),
        _ => None,
    }).ok_or_else(|| "Add the executing Frog and its API token in Devices".into())
}

pub(crate) fn settings_path(config_path: &Path) -> PathBuf {
    config_path.with_file_name("frog-api.json")
}
