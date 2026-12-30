use crate::{
    cloud::{SavedXiaomiAccount, XiaomiAccountView},
    devices::{
        bedside_lamp::LampConfig,
        bosch_dishwasher::BoschConfig,
        frog::FrogConfig,
        gate::{GateSettings, IntelparkAccount},
        polaris_kettle::KettleConfig,
        robot_vacuum::RobotVacuumConfig,
        openwrt::OpenWrtConfig,
        pixel::PixelConfig,
        tv::TvConfig,
    },
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};
use tauri::{AppHandle, Manager};
use tauri_plugin_clipboard_manager::ClipboardExt;
use uuid::Uuid;

mod clipboard;
pub(crate) mod full_sync;
pub(crate) mod sync;

const VERSION: u32 = 1;
const REVISION_KEY: &str = "_frog_config_revision";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum DeviceExecutorMode {
    #[default]
    Always,
    RelayOnly,
    Never,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct AppConfig {
    version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) device_executor: Option<Uuid>,
    #[serde(default)]
    pub(crate) device_executor_mode: DeviceExecutorMode,
    #[serde(default)]
    pub(crate) xiaomi_accounts: Vec<SavedXiaomiAccount>,
    #[serde(default)]
    pub(crate) intelpark: Option<IntelparkAccount>,
    pub(crate) devices: Vec<DeviceEntry>,
    #[serde(skip)]
    skipped_devices: Vec<SkippedDevice>,
}

#[derive(Clone)]
struct SkippedDevice {
    position: usize,
    entry: toml::Value,
}

impl SkippedDevice {
    fn notice(&self) -> String {
        let name = self.entry.get("name").and_then(toml::Value::as_str);
        let kind = self
            .entry
            .get("settings")
            .and_then(|settings| settings.get("type"))
            .and_then(toml::Value::as_str)
            .filter(|kind| {
                kind.len() <= 40
                    && kind.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
            });
        let label = match name {
            Some(name) if !name.trim().is_empty() => name.chars().take(80).collect(),
            _ => format!("Device entry {}", self.position + 1),
        };
        match kind {
            Some(kind) => format!("{label} ({kind}) has unsupported or invalid settings."),
            None => format!("{label} has an invalid device entry."),
        }
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            version: VERSION,
            device_executor: None,
            device_executor_mode: DeviceExecutorMode::default(),
            xiaomi_accounts: Vec::new(),
            intelpark: None,
            devices: Vec::new(),
            skipped_devices: Vec::new(),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct DeviceEntry {
    pub id: String,
    pub name: String,
    pub settings: DeviceSettings,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum DeviceSettings {
    Tv(TvConfig),
    Frog(FrogConfig),
    BedsideLamp(LampConfig),
    ColorBulb(LampConfig),
    PolarisKettle(KettleConfig),
    BoschDishwasher(BoschConfig),
    RobotVacuum(RobotVacuumConfig),
    Gate(GateSettings),
    Pixel(PixelConfig),
    #[serde(rename = "openwrt")]
    OpenWrt(OpenWrtConfig),
    Qingping(crate::devices::qingping::Settings),
}

impl DeviceSettings {
    pub(crate) fn kind(&self) -> &'static str {
        match self {
            Self::Tv(_) => "tv",
            Self::Frog(_) => "frog",
            Self::BedsideLamp(_) => "bedside_lamp",
            Self::ColorBulb(_) => "color_bulb",
            Self::PolarisKettle(_) => "polaris_kettle",
            Self::BoschDishwasher(_) => "bosch_dishwasher",
            Self::RobotVacuum(_) => "robot_vacuum",
            Self::Gate(_) => "gate",
            Self::Pixel(_) => "pixel",
            Self::OpenWrt(_) => "openwrt",
            Self::Qingping(_) => "qingping",
        }
    }
}

#[derive(Serialize)]
pub(crate) struct DeviceSummary {
    id: String,
    name: String,
    #[serde(rename = "type")]
    device_type: &'static str,
    address: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    can_wake: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    quick_temperatures: Option<[u8; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    quick_programs: Option<[u32; 2]>,
}

impl From<&DeviceEntry> for DeviceSummary {
    fn from(device: &DeviceEntry) -> Self {
        let address = match &device.settings {
            DeviceSettings::Tv(settings) => settings.tv_ip.clone(),
            DeviceSettings::Frog(settings) => settings.host.clone(),
            DeviceSettings::BedsideLamp(settings) | DeviceSettings::ColorBulb(settings) => settings.ip.clone(),
            DeviceSettings::PolarisKettle(settings) => settings.ip.to_string(),
            DeviceSettings::BoschDishwasher(settings) => settings.ip.to_string(),
            DeviceSettings::RobotVacuum(settings) => settings.ip.clone(),
            DeviceSettings::Gate(settings) => settings.property.clone(),
            DeviceSettings::Pixel(settings) => settings.address(),
            DeviceSettings::OpenWrt(settings) => settings.host.clone(),
            DeviceSettings::Qingping(settings) => settings.host.clone(),
        };
        Self {
            id: device.id.clone(),
            name: device.name.clone(),
            device_type: device.settings.kind(),
            address,
            can_wake: match &device.settings {
                DeviceSettings::Frog(settings) => Some(settings.can_wake()),
                _ => None,
            },
            quick_programs: match &device.settings {
                DeviceSettings::BoschDishwasher(settings) => settings.quick_programs,
                _ => None,
            },
            quick_temperatures: match &device.settings {
                DeviceSettings::PolarisKettle(settings) => Some(settings.quick_temperatures),
                _ => None,
            },
        }
    }
}

pub(crate) fn lock(path: &Path) -> Result<File, String> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("lock"))
        .map_err(|error| error.to_string())?;
    // The desktop and Windows boot receiver can access this file in different processes.
    fs2::FileExt::lock_exclusive(&file).map_err(|error| error.to_string())?;
    Ok(file)
}

pub(crate) fn path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("frog.toml"))
}

fn read_unlocked(app: &AppHandle, path: &Path) -> Result<AppConfig, String> {
    if !path.exists() {
        let config = migrate(app)?;
        write_file(path, &config)?;
        return Ok(config);
    }
    read_file_unlocked(path)?.ok_or_else(|| "Frog configuration file was removed".into())
}

pub(crate) fn parse(source: &str) -> Result<AppConfig, String> {
    let mut document: toml::Table =
        toml::from_str(source).map_err(|e| format!("Invalid Frog config: {e}"))?;
    let Some(toml::Value::Array(devices)) =
        document.insert("devices".into(), toml::Value::Array(Vec::new()))
    else {
        return Err("Invalid Frog config: expected a devices array".into());
    };
    let mut config: AppConfig = toml::Value::Table(document)
        .try_into()
        .map_err(|e| format!("Invalid Frog config: {e}"))?;
    let mut previous_executors = std::collections::HashSet::new();
    for (position, entry) in devices.into_iter().enumerate() {
        let mut updated = entry.clone();
        migrate_computer_entry(&mut updated);
        match updated.try_into::<DeviceEntry>() {
            Ok(device) => {
                if !matches!(device.settings, DeviceSettings::Frog(_)) {
                    if let Some(id) = entry.get("executor").and_then(toml::Value::as_str).and_then(|id| Uuid::parse_str(id).ok()) {
                        previous_executors.insert(id);
                    }
                }
                config.devices.push(device);
            }
            Err(_) => config.skipped_devices.push(SkippedDevice { position, entry }),
        }
    }
    if config.device_executor.is_none() && previous_executors.len() == 1 {
        config.device_executor = previous_executors.into_iter().next();
    }
    validate(&config)?;
    Ok(config)
}

fn migrate_computer_entry(entry: &mut toml::Value) {
    let Some(settings) = entry.get_mut("settings").and_then(toml::Value::as_table_mut) else {
        return;
    };
    if settings.get("type").and_then(toml::Value::as_str) != Some("computer") {
        return;
    }
    if settings.get("transport").and_then(toml::Value::as_str) != Some("frog") {
        settings.insert("port".into(), toml::Value::Integer(crate::frog_api::PORT.into()));
    }
    let peer_id = settings.get("peer_code").and_then(toml::Value::as_str)
        .and_then(|code| code.strip_prefix("frog-v1:"))
        .and_then(|code| code.split_once(':'))
        .and_then(|(id, _)| Uuid::parse_str(id).ok());
    if let Some(id) = peer_id {
        settings.insert("peer_id".into(), toml::Value::String(id.to_string()));
    }
    settings.insert("type".into(), toml::Value::String("frog".into()));
}

fn serialize(config: &AppConfig) -> Result<String, String> {
    serialize_with_profiles(config, true)
}

fn serialize_with_profiles(config: &AppConfig, compact_profiles: bool) -> Result<String, String> {
    let mut document = toml::Value::try_from(config).map_err(|e| e.to_string())?;
    let devices = document
        .get_mut("devices")
        .and_then(toml::Value::as_array_mut)
        .ok_or("Could not serialize Frog devices")?;
    if compact_profiles {
        for (device, stored) in config.devices.iter().zip(devices.iter_mut()) {
            if let DeviceSettings::BoschDishwasher(settings) = &device.settings {
                if let Some(id) = settings.bundled_profile_id() {
                    let profile = stored.get_mut("settings")
                        .and_then(|settings| settings.get_mut("profile"))
                        .ok_or("Could not serialize the Bosch dishwasher profile")?;
                    *profile = toml::Value::String(id.into());
                }
            }
        }
    }
    for skipped in &config.skipped_devices {
        devices.insert(skipped.position.min(devices.len()), skipped.entry.clone());
    }
    toml::to_string_pretty(&document).map_err(|e| e.to_string())
}

pub(crate) fn read_file(path: &Path) -> Result<AppConfig, String> {
    read_file_if_present(path)?.ok_or_else(|| "Frog configuration file does not exist".into())
}

pub(crate) fn read_file_if_present(path: &Path) -> Result<Option<AppConfig>, String> {
    let _guard = lock(path)?;
    let mut config = read_file_unlocked(path)?;
    if let Some(config) = config.as_mut() {
        sync::recover_projection(path, config)?;
    }
    Ok(config)
}

fn read_file_unlocked(path: &Path) -> Result<Option<AppConfig>, String> {
    match fs::read_to_string(path) {
        Ok(source) => parse(&source).map(Some),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

pub(crate) fn update_file<T>(
    path: &Path,
    edit: impl FnOnce(&mut AppConfig) -> Result<T, String>,
) -> Result<T, String> {
    let _guard = lock(path)?;
    let mut config = read_file_unlocked(path)?.ok_or("Frog configuration file does not exist")?;
    sync::recover_projection(path, &mut config)?;
    let result = edit(&mut config)?;
    write_file(path, &config)?;
    Ok(result)
}

pub(crate) fn export_file(path: &Path) -> Result<String, String> {
    let _guard = lock(path)?;
    export_file_unlocked(path)
}

fn export_file_unlocked(path: &Path) -> Result<String, String> {
    // Keep the network config format compatible with Frog peers that predate catalog IDs.
    serialize_with_profiles(&read_file_unlocked(path)?.unwrap_or_default(), false)
}

pub(crate) fn replace_file(
    path: &Path,
    imported: &AppConfig,
    check_current: Option<&dyn Fn(&str) -> bool>,
) -> Result<bool, String> {
    let _guard = lock(path)?;
    if let Some(check) = check_current {
        if !check(&export_file_unlocked(path)?) {
            return Ok(false);
        }
    }
    write_file(path, imported)?;
    Ok(true)
}

fn validate(config: &AppConfig) -> Result<(), String> {
    if config.version != VERSION {
        return Err(format!(
            "Unsupported Frog config version {}",
            config.version
        ));
    }
    let mut ids = std::collections::HashSet::new();
    let mut accounts = std::collections::HashSet::new();
    for account in &config.xiaomi_accounts {
        if account.user_id.is_empty()
            || !accounts.insert(&account.user_id)
            || account.ssecurity.is_empty()
            || account.service_token.is_empty()
        {
            return Err("Xiaomi account sessions must be complete and unique".into());
        }
    }
    if let Some(account) = &config.intelpark {
        account.validate()?;
    }
    let mut gates = std::collections::HashSet::new();
    let mut kettles = std::collections::HashSet::new();
    for device in &config.devices {
        if Uuid::parse_str(&device.id).is_err() || !ids.insert(&device.id) {
            return Err("Device IDs must be unique UUIDs".into());
        }
        if device.name.trim().is_empty() || device.name.len() > 80 {
            return Err("Device name must be 1 to 80 characters".into());
        }
        match &device.settings {
            DeviceSettings::Qingping(settings) => settings.validate()?,
            DeviceSettings::Tv(settings) => settings.validate()?,
            DeviceSettings::Frog(settings) => settings.validate()?,
            DeviceSettings::Pixel(settings) => settings.validate()?,
            DeviceSettings::OpenWrt(settings) => { if settings.host.trim().is_empty() || settings.port == 0 || settings.username.trim().is_empty() { return Err("Invalid OpenWrt settings".into()); } }
            DeviceSettings::BoschDishwasher(settings) => settings.validate()?,
            DeviceSettings::RobotVacuum(settings) => settings.validate()?,
            DeviceSettings::BedsideLamp(settings) => settings.validate()?,
            DeviceSettings::ColorBulb(settings) => settings.validate()?,
            DeviceSettings::PolarisKettle(settings) => {
                settings.validate()?;
                if !kettles.insert(settings.mac.to_ascii_lowercase()) {
                    return Err("Polaris kettle devices must be unique".into());
                }
            }
            DeviceSettings::Gate(settings) => {
                settings.validate()?;
                if !gates.insert((&settings.phone, settings.gate_id)) {
                    return Err("Intelpark gate devices must be unique".into());
                }
            }
        }
    }
    Ok(())
}

fn revision_from_source(source: &str) -> i64 {
    toml::from_str::<toml::Table>(source)
        .ok()
        .and_then(|table| table.get(REVISION_KEY).and_then(toml::Value::as_integer))
        .filter(|revision| *revision > 0)
        .unwrap_or(1)
}

fn config_revision(path: &Path) -> Result<i64, String> {
    let source = fs::read_to_string(path).map_err(|error| error.to_string())?;
    Ok(revision_from_source(&source))
}

fn write_file(path: &Path, config: &AppConfig) -> Result<(), String> {
    validate(config)?;
    let serialized = serialize(config)?;
    let revision = match fs::read_to_string(path) {
        Ok(previous) => {
            let revision = revision_from_source(&previous);
            let unchanged = parse(&previous)
                .and_then(|config| serialize(&config))
                .is_ok_and(|config| config == serialized);
            if unchanged {
                revision
            } else {
                full_sync::next_revision(path, revision)?
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => 1,
        Err(error) => return Err(error.to_string()),
    };
    let directory = path.parent().ok_or("Missing Frog configuration directory")?;
    let mut file = tempfile::NamedTempFile::new_in(directory).map_err(|e| e.to_string())?;
    writeln!(file, "{REVISION_KEY} = {revision}")
        .and_then(|_| file.write_all(serialized.as_bytes()))
        .map_err(|e| e.to_string())?;
    file.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}

fn refresh_widgets(app: &AppHandle) {
    #[cfg(target_os = "android")]
    {
        use tauri_plugin_tv_python::TvPythonExt;
        let _ = app.tv_python().refresh_widgets();
    }
    #[cfg(not(target_os = "android"))]
    let _ = app;
}

pub(crate) fn read(app: &AppHandle) -> Result<AppConfig, String> {
    let path = path(app)?;
    let _guard = lock(&path)?;
    let mut config = read_unlocked(app, &path)?;
    sync::recover_projection(&path, &mut config)?;
    Ok(config)
}

pub(crate) fn update<T>(
    app: &AppHandle,
    edit: impl FnOnce(&mut AppConfig) -> Result<T, String>,
) -> Result<T, String> {
    let path = path(app)?;
    let guard = lock(&path)?;
    let mut config = read_unlocked(app, &path)?;
    sync::recover_projection(&path, &mut config)?;
    let result = edit(&mut config)?;
    write_file(&path, &config)?;
    drop(guard);
    refresh_widgets(app);
    Ok(result)
}

impl AppConfig {
    pub fn device(&self, id: &str) -> Result<&DeviceEntry, String> {
        self.devices
            .iter()
            .find(|device| device.id == id)
            .ok_or_else(|| "Device not found".into())
    }
    pub fn device_mut(&mut self, id: &str) -> Result<&mut DeviceEntry, String> {
        self.devices
            .iter_mut()
            .find(|device| device.id == id)
            .ok_or_else(|| "Device not found".into())
    }
}

pub(crate) fn tv(app: &AppHandle, id: &str) -> Result<TvConfig, String> {
    match &read(app)?.device(id)?.settings {
        DeviceSettings::Tv(settings) => Ok(settings.clone()),
        _ => Err("Selected device is not a TV".into()),
    }
}

#[tauri::command]
pub(crate) fn list_xiaomi_accounts(app: AppHandle) -> Result<Vec<XiaomiAccountView>, String> {
    Ok(read(&app)?
        .xiaomi_accounts
        .iter()
        .map(XiaomiAccountView::from)
        .collect())
}

#[tauri::command]
pub(crate) fn remove_xiaomi_account(app: AppHandle, user_id: String) -> Result<(), String> {
    update(&app, |store| {
        let index = store.xiaomi_accounts.iter().position(|account| account.user_id == user_id)
            .ok_or("Saved Xiaomi account not found")?;
        store.xiaomi_accounts.remove(index);
        Ok(())
    })
}

pub(crate) fn save_xiaomi_account(
    app: &AppHandle,
    account: SavedXiaomiAccount,
) -> Result<(), String> {
    update(app, |store| {
        if let Some(existing) = store
            .xiaomi_accounts
            .iter_mut()
            .find(|item| item.user_id == account.user_id)
        {
            *existing = account;
        } else {
            store.xiaomi_accounts.push(account);
        }
        Ok(())
    })
}

#[tauri::command]
pub(crate) fn list_devices(app: AppHandle) -> Result<Vec<DeviceSummary>, String> {
    Ok(read(&app)?
        .devices
        .iter()
        .map(DeviceSummary::from)
        .collect())
}

#[tauri::command]
pub(crate) fn device_config_notices(app: AppHandle) -> Result<Vec<String>, String> {
    Ok(read(&app)?
        .skipped_devices
        .iter()
        .map(SkippedDevice::notice)
        .collect())
}

#[tauri::command]
pub(crate) fn reorder_device(
    app: AppHandle,
    device_id: String,
    target_id: String,
) -> Result<Vec<DeviceSummary>, String> {
    update(&app, |config| {
        let index = config.devices.iter().position(|device| device.id == device_id)
            .ok_or("Device not found")?;
        let target = config.devices.iter().position(|device| device.id == target_id)
            .ok_or("Destination device not found")?;
        let device = config.devices.remove(index);
        config.devices.insert(target, device);
        Ok(config.devices.iter().map(DeviceSummary::from).collect())
    })
}

#[tauri::command]
pub(crate) fn rename_device(app: AppHandle, device_id: String, name: String) -> Result<DeviceSummary, String> {
    update(&app, |config| {
        let device = config.device_mut(&device_id)?;
        device.name = name.trim().into();
        Ok(DeviceSummary::from(&*device))
    })
}

#[tauri::command]
pub(crate) fn remove_device(app: AppHandle, device_id: String) -> Result<(), String> {
    update(&app, |config| {
        let old_len = config.devices.len();
        config.devices.retain(|device| device.id != device_id);
        if config.devices.len() == old_len {
            return Err("Device not found".into());
        }
        Ok(())
    })
}

#[tauri::command]
pub(crate) fn export_config_to_clipboard(app: AppHandle) -> Result<(), String> {
    let content = clipboard::encode(&serialize(&read(&app)?)?)?;
    app.clipboard()
        .write_text(content)
        .map_err(|e| format!("Clipboard export failed: {e}"))
}

#[tauri::command]
pub(crate) fn import_config_from_clipboard(app: AppHandle) -> Result<Vec<DeviceSummary>, String> {
    #[cfg(not(target_os = "android"))]
    let content = app
        .clipboard()
        .read_text()
        .map_err(|e| format!("Clipboard import failed: {e}"))?;
    #[cfg(target_os = "android")]
    let content = {
        use tauri_plugin_tv_python::TvPythonExt;
        app.tv_python()
            .read_clipboard_text()
            .map_err(|e| format!("Clipboard import failed: {e}"))?
    };
    import_text(&app, &content)
}

fn import_text(app: &AppHandle, text: &str) -> Result<Vec<DeviceSummary>, String> {
    let source = clipboard::decode(text)?;
    let path = path(app)?;
    let guard = lock(&path)?;
    let mut config = read_unlocked(app, &path)?;
    if !sync::import_edit(&path, &mut config, &source)? {
        let imported = parse(&source)?;
        sync::recover_projection(&path, &mut config)?;
        write_file(&path, &imported)?;
        config = imported;
    }
    drop(guard);
    sync::notify(app);
    Ok(config.devices.iter().map(DeviceSummary::from).collect())
}

pub(crate) fn refresh_after_replacement(app: &AppHandle) {
    refresh_widgets(app);
    app.state::<std::sync::Arc<crate::devices::gate_media::Media>>().clear();
}

fn migrate(app: &AppHandle) -> Result<AppConfig, String> {
    let app_dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    let dev_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tv");
    let old_tv = if cfg!(debug_assertions) {
        dev_dir.join("settings.toml")
    } else {
        app_dir.join("settings.toml")
    };
    let fallback_key = if cfg!(debug_assertions) {
        Some(dev_dir.join(".tv_root_key"))
    } else {
        None
    };
    migrate_files(
        &old_tv,
        fallback_key.as_deref(),
        &app_dir.join("bedside_lamp.toml"),
    )
}

fn migrate_files(
    old_tv: &Path,
    fallback_key: Option<&Path>,
    old_lamp: &Path,
) -> Result<AppConfig, String> {
    let mut config = AppConfig::default();
    if old_tv.exists() {
        let mut tv: TvConfig =
            toml::from_str(&fs::read_to_string(&old_tv).map_err(|e| e.to_string())?)
                .map_err(|e| format!("Invalid old TV config: {e}"))?;
        if !tv.root_key_path.is_empty() {
            tv.root_private_key = fs::read_to_string(&tv.root_key_path)
                .map_err(|e| format!("Could not import TV SSH key: {e}"))?;
        } else if let Some(key_path) = fallback_key.filter(|path| path.exists()) {
            tv.root_private_key = fs::read_to_string(key_path)
                .map_err(|e| format!("Could not import TV SSH key: {e}"))?;
        }
        tv.root_key_path.clear();
        config.devices.push(DeviceEntry {
            id: Uuid::new_v4().to_string(),
            name: "LG TV".into(),
            settings: DeviceSettings::Tv(tv),
        });
    }
    let lamp = if old_lamp.exists() {
        Some(
            toml::from_str::<LampConfig>(&fs::read_to_string(old_lamp).map_err(|e| e.to_string())?)
                .map_err(|e| format!("Invalid old lamp config: {e}"))?,
        )
    } else {
        LampConfig::import_existing_token()
    };
    if let Some(lamp) = lamp {
        config.devices.push(DeviceEntry {
            id: Uuid::new_v4().to_string(),
            name: "Mi Bedside Lamp".into(),
            settings: DeviceSettings::BedsideLamp(lamp),
        });
    }
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_matching_dishwasher_profiles_by_reference() {
        let source = r#"
version = 1
[[devices]]
id = "764981b2-d8c5-4db4-b0aa-75bdaeab15a4"
name = "Dishwasher"
[devices.settings]
type = "bosch_dishwasher"
ip = "192.168.1.5"
identifier = "test-dishwasher"
key = "AAAAAAAAAAAAAAAAAAAAAA"
keyType = "tls"
profile = "bosch-dishwasher-v1"
"#;
        let config = parse(source).unwrap();
        assert_eq!(config.devices.len(), 1);
        let compact = serialize(&config).unwrap();
        assert!(compact.contains("profile = \"bosch-dishwasher-v1\""));
        let expanded = serialize_with_profiles(&config, false).unwrap();
        assert!(expanded.contains("[devices.settings.profile.features."));
        assert_eq!(serialize(&parse(&expanded).unwrap()).unwrap(), compact);
        let custom = if expanded.contains("fullOptionSet = true") {
            expanded.replace("fullOptionSet = true", "fullOptionSet = false")
        } else {
            expanded.replace("fullOptionSet = false", "fullOptionSet = true")
        };
        assert!(serialize(&parse(&custom).unwrap()).unwrap().contains("[devices.settings.profile.features."));
    }

    #[test]
    fn migrates_existing_device_assignments_to_one_default() {
        let executor = Uuid::new_v4();
        let id = Uuid::new_v4();
        let entry = format!(
            r#"[[devices]]
id = "{id}"
name = "Lamp"
executor = "{executor}"
[devices.settings]
type = "bedside_lamp"
"#,
        );
        let config = parse(&format!("version = 1\n{entry}")).unwrap();
        assert_eq!(config.device_executor, Some(executor));
        let stored: toml::Value = serialize(&config).unwrap().parse().unwrap();
        assert_eq!(stored["device_executor"].as_str().unwrap(), executor.to_string());
        assert!(stored["devices"][0].get("executor").is_none());

        let explicit = Uuid::new_v4();
        let config = parse(&format!("version = 1\ndevice_executor = \"{explicit}\"\n{entry}")).unwrap();
        assert_eq!(config.device_executor, Some(explicit));
    }

    #[test]
    fn computer_entries_migrate_to_frog_peers_without_old_credentials() {
        let config = parse(r#"
version = 1
[[devices]]
id = "d44509c4-656a-4f1b-9748-a2b0bc89bcdb"
name = "Desk PC"
[devices.settings]
type = "computer"
host = "192.168.1.50"
port = 47921
transport = "frog"
os = "windows"
mac = "00:12:34:56:78:90"
broadcast = "192.168.1.255"
peer_code = "frog-v1:da9e512e-6a39-4f37-bf00-e38ef2d2f870:old-credential"
[[devices]]
id = "0abdace3-8cc6-44a8-b8aa-649c6914de38"
name = "Mac"
[devices.settings]
type = "computer"
host = "mac.local"
port = 22
os = "macos"
private_key = "old-ssh-key"
mac = ""
broadcast = "255.255.255.255"
"#).unwrap();
        let DeviceSettings::Frog(pc) = &config.devices[0].settings else { panic!("Expected a Frog peer"); };
        assert_eq!(config.devices[0].name, "Desk PC");
        assert_eq!(pc.host, "192.168.1.50");
        assert_eq!(pc.port, 47921);
        assert_eq!(pc.peer_id.unwrap().to_string(), "da9e512e-6a39-4f37-bf00-e38ef2d2f870");
        assert_eq!(pc.wake.mac, "00:12:34:56:78:90");
        assert_eq!(pc.wake.broadcast.to_string(), "192.168.1.255");
        let DeviceSettings::Frog(mac) = &config.devices[1].settings else { panic!("Expected a Frog peer"); };
        assert_eq!(mac.host, "mac.local");
        assert_eq!(mac.port, 47921);
        assert!(pc.token.is_empty() && mac.token.is_empty());
        let exported = serialize(&config).unwrap();
        assert!(!exported.contains("old-credential") && !exported.contains("old-ssh-key"));
        assert_eq!(parse(&exported).unwrap().devices.len(), 2);
    }
    #[test]
    fn config_round_trip() {
        let mut tv = TvConfig::default();
        tv.root_private_key =
            "-----BEGIN OPENSSH PRIVATE KEY-----\nexample\n-----END OPENSSH PRIVATE KEY-----\n"
                .into();
        tv.webos_client_key = "pairing-secret".into();
        let mut lamp = LampConfig::default();
        lamp.token = "0123456789abcdef0123456789abcdef".into();
        lamp.last_brightness = Some(73);
        let config = AppConfig {
            version: VERSION,
            device_executor: None,
            device_executor_mode: DeviceExecutorMode::default(),
            xiaomi_accounts: vec![SavedXiaomiAccount {
                username: "user@example.com".into(),
                user_id: "12345".into(),
                ssecurity: "session-security".into(),
                service_token: "session-token".into(),
                region: "ru".into(),
            }],
            intelpark: None,
            devices: vec![
                DeviceEntry {
                    id: Uuid::new_v4().to_string(),
                    name: "TV 1".into(),
                    settings: DeviceSettings::Tv(tv),
                },
                DeviceEntry {
                    id: Uuid::new_v4().to_string(),
                    name: "Lamp 1".into(),
                    settings: DeviceSettings::BedsideLamp(lamp),
                },
            ],
            skipped_devices: Vec::new(),
        };
        let text = serialize(&config).unwrap();
        let parsed = parse(&text).unwrap();
        assert_eq!(parsed.devices.len(), 2);
        assert_eq!(parsed.xiaomi_accounts[0].service_token, "session-token");
        let DeviceSettings::Tv(tv) = &parsed.devices[0].settings else {
            panic!("TV changed type")
        };
        assert_eq!(tv.webos_client_key, "pairing-secret");
        assert!(tv.root_private_key.contains("BEGIN OPENSSH"));
        let DeviceSettings::BedsideLamp(lamp) = &parsed.devices[1].settings else {
            panic!("lamp changed type")
        };
        assert_eq!(lamp.token, "0123456789abcdef0123456789abcdef");
        assert_eq!(lamp.last_brightness, Some(73));
        assert!(!text.contains("root_key_path"));
    }

    #[test]
    fn skips_unreadable_devices_and_preserves_them_when_saving() {
        let mut config = AppConfig::default();
        config.devices.push(DeviceEntry {
            id: Uuid::new_v4().to_string(),
            name: "TV".into(),
            settings: DeviceSettings::Tv(TvConfig::default()),
        });
        let mut document: toml::Value = toml::from_str(&serialize(&config).unwrap()).unwrap();
        let devices = document["devices"].as_array_mut().unwrap();
        let unsupported: toml::Value = toml::from_str(
            r#"
name = "Future device"
[settings]
type = "future_device"
[settings.connection]
token = "sample-token"
"#,
        )
        .unwrap();
        let malformed: toml::Value = toml::from_str(
            r#"
name = "Invalid TV"
[settings]
type = "tv"
tv_ip = 123
"#,
        )
        .unwrap();
        devices.insert(0, unsupported.clone());
        devices.push(malformed.clone());

        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("frog.toml");
        fs::write(&path, toml::to_string(&document).unwrap()).unwrap();
        let parsed = read_file(&path).unwrap();
        assert_eq!(parsed.devices.len(), 1);
        assert_eq!(parsed.devices[0].name, "TV");
        assert_eq!(parsed.skipped_devices.len(), 2);
        let notice = parsed.skipped_devices[0].notice();
        assert!(notice.contains("Future device (future_device)"));
        assert!(!notice.contains("sample-token"));

        update_file(&path, |config| {
            config.devices[0].name = "Renamed TV".into();
            Ok(())
        })
        .unwrap();
        let saved: toml::Value = toml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let devices = saved["devices"].as_array().unwrap();
        assert_eq!(devices[0], unsupported);
        assert_eq!(devices[1]["name"].as_str(), Some("Renamed TV"));
        assert_eq!(devices[2], malformed);
        assert_eq!(read_file(&path).unwrap().skipped_devices.len(), 2);
    }

    #[test]
    fn kettle_quick_temperatures_default_and_round_trip() {
        let legacy = r#"
version = 1

[[devices]]
id = "764981b2-d8c5-4db4-b0aa-75bdaeab15a4"
name = "Kettle"

[devices.settings]
type = "polaris_kettle"
ip = "192.0.2.1"
mac = "0123456789ab"
model_id = 29
token = "0123456789abcdef0123456789abcdef"
"#;
        let mut config = parse(legacy).unwrap();
        let DeviceSettings::PolarisKettle(settings) = &mut config.devices[0].settings else {
            panic!("expected a kettle")
        };
        assert_eq!(settings.quick_temperatures, [70, 100]);
        settings.quick_temperatures = [45, 95];
        let saved = toml::to_string_pretty(&config).unwrap();
        let restored = parse(&saved).unwrap();
        let summary = DeviceSummary::from(&restored.devices[0]);
        assert_eq!(summary.quick_temperatures, Some([45, 95]));
        let restored = parse(&format!("{legacy}quick_temperatures = [45, 80, 95]\n")).unwrap();
        let summary = DeviceSummary::from(&restored.devices[0]);
        assert_eq!(summary.quick_temperatures, Some([45, 95]));
        assert!(parse(&format!("{legacy}quick_temperatures = [46, 95]\n")).is_err());
        let malformed = parse(&format!("{legacy}quick_temperatures = [95]\n")).unwrap();
        assert_eq!(malformed.skipped_devices.len(), 1);
    }

    #[test]
    fn rejects_duplicate_device_ids() {
        let id = Uuid::new_v4().to_string();
        let config = AppConfig {
            version: VERSION,
            device_executor: None,
            device_executor_mode: DeviceExecutorMode::default(),
            xiaomi_accounts: Vec::new(),
            intelpark: None,
            devices: vec![
                DeviceEntry {
                    id: id.clone(),
                    name: "TV 1".into(),
                    settings: DeviceSettings::Tv(TvConfig::default()),
                },
                DeviceEntry {
                    id,
                    name: "TV 2".into(),
                    settings: DeviceSettings::Tv(TvConfig::default()),
                },
            ],
            skipped_devices: Vec::new(),
        };
        assert!(parse(&toml::to_string_pretty(&config).unwrap()).is_err());
    }

    #[test]
    fn migrates_existing_credentials() {
        let temp = tempfile::tempdir().unwrap();
        let key = temp.path().join("old_key");
        fs::write(&key, "private-key-sample").unwrap();
        let old_tv = temp.path().join("settings.toml");
        let old_lamp = temp.path().join("bedside_lamp.toml");
        let tv = format!(
            "{}\nroot_key_path = {}\n",
            toml::to_string(&TvConfig::default()).unwrap(),
            toml::Value::String(key.to_string_lossy().into_owned())
        );
        fs::write(&old_tv, tv).unwrap();
        let mut lamp = LampConfig::default();
        lamp.token = "0123456789abcdef0123456789abcdef".into();
        fs::write(&old_lamp, toml::to_string(&lamp).unwrap()).unwrap();
        let migrated = migrate_files(&old_tv, None, &old_lamp).unwrap();
        assert_eq!(migrated.devices.len(), 2);
        let DeviceSettings::Tv(tv) = &migrated.devices[0].settings else {
            panic!("TV changed type")
        };
        assert_eq!(tv.root_private_key, "private-key-sample");
        let DeviceSettings::BedsideLamp(lamp) = &migrated.devices[1].settings else {
            panic!("lamp changed type")
        };
        assert_eq!(lamp.token, "0123456789abcdef0123456789abcdef");
    }
}
