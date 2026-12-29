use super::{
    client::{self, PeerClient},
    device_error, internal, server, ApiError, ApiResult, Controller,
};
use crate::{
    autostart, config,
    devices::{bedside_lamp, bosch_dishwasher, frog, gate, pixel, polaris_kettle, robot_vacuum, tv},
    discovery, setup, updates,
};
use hyper::{body::Bytes, Method, StatusCode};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};
use uuid::Uuid;

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Operation {
    ApiStatus,
    RotateApiToken,
    RelayStatus,
    SaveRelaySettings,
    StartupSettings,
    SetOpenAtLogin,
    SetReceiverAtBoot,
    CheckAppUpdate,
    DownloadAppUpdate,
    ListDevices,
    DeviceConfigNotices,
    ReorderDevice,
    RenameDevice,
    RemoveDevice,
    DeviceExecutors,
    SetDefaultDeviceExecutor,
    SetDeviceExecutorMode,
    GetFrogSettings,
    SaveFrog,
    FrogPeerState,
    FrogPeerPower,
    GetLampConfig,
    SaveLampConfig,
    GetLampState,
    SetLampPower,
    SetLampBrightness,
    SetLampTemperature,
    SetLampRgb,
    GetConfig,
    SaveConfig,
    GetState,
    TvStatus,
    SetVolume,
    SetOutput,
    GetPairedDevices,
    ConnectHeadphones,
    RemoteButton,
    AddPolarisKettle,
    SaveBoschDishwasher,
    SetBoschQuickPrograms,
    BoschDishwasher,
    PolarisKettle,
    SetKettleQuickTemperatures,
    RobotVacuum,
    SaveRobotVacuum,
    SetRobotVacuumConfig,
    GetRobotVacuumConfig,
    Intelpark,
    GateNumber,
    AddPixel,
    UpdatePixel,
    PixelStatus,
    PixelInbox,
    PixelSendSms,
    PixelArm,
    PixelAudio,
    PixelEnd,
    DiscoverDevices,
    ProbeDevice,
    FinishManualLamp,
    BeginXiaomiSetup,
    SubmitXiaomiCaptcha,
    SubmitXiaomiEmail,
    FinishCloudLamp,
    UseXiaomiAccount,
    ListXiaomiAccounts,
    RemoveXiaomiAccount,
    CheckXiaomiAccount,
    PairNewTv,
    FinishNewTv,
    CancelDeviceSetup,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Call {
    operation: Operation,
    #[serde(default)]
    args: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    executor: Option<Uuid>,
}

fn argument<T: DeserializeOwned>(args: &Value, name: &str) -> Result<T, String> {
    serde_json::from_value(args.get(name).cloned().unwrap_or(Value::Null))
        .map_err(|_| format!("Invalid or missing argument: {name}"))
}

fn value<T: Serialize>(result: Result<T, String>) -> Result<Value, String> {
    serde_json::to_value(result?).map_err(|error| error.to_string())
}

impl Call {
    fn device_id(&self) -> Option<&str> {
        use Operation::*;
        let args = &self.args;
        match self.operation {
            GetLampConfig
            | SaveLampConfig
            | GetLampState
            | SetLampPower
            | SetLampBrightness
            | SetLampTemperature
            | SetLampRgb
            | GetConfig
            | SaveConfig
            | GetState
            | TvStatus
            | SetVolume
            | SetOutput
            | GetPairedDevices
            | ConnectHeadphones
            | RemoteButton
            | PolarisKettle
            | BoschDishwasher
            | SetBoschQuickPrograms
            | SetKettleQuickTemperatures
            | UpdatePixel
            | PixelStatus
            | PixelInbox
            | PixelSendSms
            | PixelArm
            | PixelAudio
            | PixelEnd
            | FrogPeerState
            | FrogPeerPower => args["deviceId"].as_str(),
            _ => None,
        }
    }

    fn saved_device_ids(&self, result: &Value) -> Vec<String> {
        use Operation::*;
        let id = |entry: &Value| entry["id"].as_str().map(str::to_owned);
        match self.operation {
            AddPolarisKettle | SaveBoschDishwasher | SetBoschQuickPrograms | AddPixel | FinishManualLamp | FinishCloudLamp | FinishNewTv | SaveRobotVacuum => {
                id(result).into_iter().collect()
            }
            SaveLampConfig | SaveConfig | UpdatePixel | SetKettleQuickTemperatures => {
                self.device_id().map(str::to_owned).into_iter().collect()
            }
            _ => Vec::new(),
        }
    }

    fn refresh_saved_settings(
        &self,
        before: &config::DeviceEntry,
        current: &mut config::DeviceEntry,
        remote: config::DeviceEntry,
    ) -> Result<(), String> {
        use Operation::*;
        let fields: &[&str] = match self.operation {
            SaveConfig => &["tv_ip", "tv_mac", "broadcast_ip", "preferred_bluetooth_address", "root_private_key"],
            SaveLampConfig => &["ip", "device_id", "token"],
            UpdatePixel => &["address"],
            SetKettleQuickTemperatures => &["quick_temperatures"],
            SetBoschQuickPrograms => &["quickPrograms"],
            SaveBoschDishwasher => &["ip", "identifier", "key", "keyType", "profile"],
            _ => return Ok(()),
        };
        if before.settings.kind() != current.settings.kind() || current.settings.kind() != remote.settings.kind() {
            return Err("Device type changed before remote settings could be saved".into());
        }
        let to_value = |settings: &config::DeviceSettings| serde_json::to_value(settings).map_err(|error| error.to_string());
        let original = to_value(&before.settings)?;
        let mut settings = to_value(&current.settings)?;
        let saved = to_value(&remote.settings)?;
        for field in fields {
            let requested = match self.operation {
                SaveConfig | SaveLampConfig => self.args["config"].get(field).is_some_and(|value| {
                    !value.is_null() && (!matches!(*field, "root_private_key" | "token")
                        || value.as_str().is_some_and(|secret| !secret.is_empty()))
                }),
                SaveBoschDishwasher if *field != "ip" => self.args["profile"].is_string(),
                _ => true,
            };
            if requested && settings.get(field) == original.get(field) {
                if let Some(value) = saved.get(field) {
                    settings[*field] = value.clone();
                } else if let Some(settings) = settings.as_object_mut() {
                    settings.remove(*field);
                }
            }
        }
        current.settings = serde_json::from_value(settings).map_err(|error| error.to_string())?;
        let name_source = match self.operation {
            SaveConfig | SaveLampConfig => &self.args["config"],
            UpdatePixel | SaveBoschDishwasher => &self.args,
            _ => return Ok(()),
        };
        if current.name == before.name && name_source["name"].is_string() {
            current.name = remote.name;
        }
        Ok(())
    }

    async fn execute(&self, controller: &Controller, local: Uuid) -> ApiResult<Value> {
        if let Some(outcome) = self.execute_core(controller, local).await {
            return outcome.map_err(device_error);
        }
        let app = controller.app.clone().ok_or_else(|| {
            ApiError(
                StatusCode::NOT_IMPLEMENTED,
                "This operation requires the Frog app on the executing device".into(),
            )
        })?;
        self.execute_app(app).await.map_err(device_error)
    }

    async fn execute_core(
        &self,
        controller: &Controller,
        local: Uuid,
    ) -> Option<Result<Value, String>> {
        use Operation::*;
        let path = &controller.config_path;
        let result = async {
            let args = &self.args;
            match self.operation {
                DeviceExecutors => {
                    let config = controller.settings().map_err(|error| error.1)?;
                    let mut local_name = "This Frog".to_owned();
                    let peers: Vec<_> = config.devices.into_iter().filter_map(|device| {
                        let config::DeviceSettings::Frog(peer) = device.settings else { return None };
                        let id = peer.peer_id?;
                        if id == local {
                            local_name = format!("{} (This Frog)", device.name);
                            return None;
                        }
                        (!peer.token.is_empty()).then(|| json!({ "id": id, "name": device.name }))
                    }).collect();
                    let mut entries = vec![json!({ "id": local, "name": local_name })];
                    entries.extend(peers);
                    Ok(json!({ "local": local, "peers": entries, "executor": config.device_executor, "mode": config.device_executor_mode }))
                }
                SetDefaultDeviceExecutor => {
                    let executor: Option<Uuid> = argument(args, "executor")?;
                    config::update_file(path, |store| {
                        if let Some(peer) = executor.filter(|peer| *peer != local) {
                            super::peer_for(store, peer)?;
                        }
                        store.device_executor = executor;
                        Ok(Value::Null)
                    })
                }
                SetDeviceExecutorMode => {
                    let mode = argument(args, "mode")?;
                    config::update_file(path, |store| {
                        store.device_executor_mode = mode;
                        Ok(Value::Null)
                    })
                }
                GetLampConfig | SaveLampConfig | GetLampState | SetLampPower
                | SetLampBrightness | SetLampTemperature | SetLampRgb => {
                    self.lamp(controller).await
                }
                RobotVacuum => { let path=path.clone(); let id=argument::<String>(args,"deviceId")?; let action=argument::<String>(args,"action")?; tokio::task::spawn_blocking(move || value(robot_vacuum::operate(&path,&id,action))).await.map_err(|_| "Vacuum request failed".to_owned())? },
                FrogPeerState => value(frog::state_at(path, &argument::<String>(args, "deviceId")?).await),
                FrogPeerPower => value(frog::power_at(
                    path,
                    &argument::<String>(args, "deviceId")?,
                    argument(args, "action")?,
                ).await),
            SetRobotVacuumConfig => value(robot_vacuum::write_config(path, &argument::<String>(args,"deviceId")?, argument(args,"name")?, argument(args,"address")?, argument(args,"device_id")?, argument(args,"token")?)),
                SetBoschQuickPrograms => value(bosch_dishwasher::set_quick_programs(
                    path, &argument::<String>(args, "deviceId")?, argument(args, "programs")?,
                )),
                SaveRobotVacuum => value(robot_vacuum::save(path, argument(args,"deviceId")?, argument(args,"name")?, argument(args,"address")?, argument(args,"device_id")?, argument(args,"token")?)),
                SaveBoschDishwasher | BoschDishwasher => {
                    let path = path.clone();
                    let args = args.clone();
                    let operation = self.operation;
                    tokio::task::spawn_blocking(move || match operation {
                        SaveBoschDishwasher => value(bosch_dishwasher::save(
                            &path, argument(&args, "deviceId")?, argument(&args, "name")?,
                            argument(&args, "address")?, argument(&args, "profile")?,
                        )),
                        BoschDishwasher => value(bosch_dishwasher::operate(
                            &path, &argument::<String>(&args, "deviceId")?, argument(&args, "action")?,
                        )),
                        _ => unreachable!(),
                    }).await.map_err(|_| "Dishwasher request failed".to_owned())?
                }
                AddPixel => value(
                    pixel::add_pixel(
                        path,
                        argument(args, "name")?,
                        argument(args, "code")?,
                        argument(args, "address")?,
                    )
                    .await,
                ),
                UpdatePixel => value(pixel::update_pixel(
                    path,
                    argument(args, "deviceId")?,
                    argument(args, "name")?,
                    argument(args, "address")?,
                )),
                PixelStatus => pixel::pixel_status(path, argument(args, "deviceId")?).await,
                PixelInbox => pixel::pixel_inbox(path, argument(args, "deviceId")?).await,
                PixelSendSms => {
                    pixel::pixel_send_sms(
                        path,
                        argument(args, "deviceId")?,
                        argument(args, "id")?,
                        argument(args, "number")?,
                        argument(args, "text")?,
                    )
                    .await
                }
                PixelArm => pixel::pixel_arm(path, argument(args, "deviceId")?).await,
                PixelAudio => {
                    pixel::pixel_audio(
                        path,
                        argument(args, "deviceId")?,
                        argument(args, "lease")?,
                        argument(args, "uplink")?,
                    )
                    .await
                }
                PixelEnd => {
                    pixel::pixel_end(path, argument(args, "deviceId")?, argument(args, "lease")?)
                        .await
                }
                Intelpark => {
                    gate::intelpark(path, &controller.media, argument(args, "request")?).await
                }
                GateNumber => value(
                    gate::gate_number(
                        path,
                        argument(args, "deviceId")?,
                        argument::<Option<bool>>(args, "dial")?.unwrap_or(false),
                    )
                    .await,
                ),
                _ => unreachable!(),
            }
        };
        match self.operation {
            DeviceExecutors | SetDefaultDeviceExecutor | SetDeviceExecutorMode | GetLampConfig | SaveLampConfig | GetLampState
            | SetLampPower | SetLampBrightness | SetLampTemperature | SetLampRgb | AddPixel
            | UpdatePixel | PixelStatus | PixelInbox | PixelSendSms | PixelArm | PixelAudio
            | PixelEnd | FrogPeerState | FrogPeerPower | Intelpark | GateNumber | SaveBoschDishwasher
            | SetBoschQuickPrograms | BoschDishwasher => Some(result.await),
            _ => None,
        }
    }

    async fn lamp(&self, controller: &Controller) -> Result<Value, String> {
        use Operation::*;
        let args = &self.args;
        let device: String = argument(args, "deviceId")?;
        let path = controller.config_path.clone();
        let operation = self.operation;
        let args = args.clone();
        let reply = tokio::task::spawn_blocking(move || match operation {
            GetLampConfig => value(bedside_lamp::read_config(&path, &device)),
            SaveLampConfig => value(bedside_lamp::write_config(
                &path,
                &device,
                argument(&args, "config")?,
            )),
            GetLampState => value(bedside_lamp::read_state_for_device(&path, &device)),
            SetLampPower => value(bedside_lamp::set_power_preserving_brightness(
                &path,
                &device,
                argument(&args, "on")?,
            )),
            SetLampBrightness => value(bedside_lamp::set_brightness(
                &path,
                &device,
                argument(&args, "brightness")?,
            )),
            SetLampTemperature => value(bedside_lamp::set_temperature(
                &path,
                &device,
                argument(&args, "temperature")?,
            )),
            SetLampRgb => value(bedside_lamp::set_rgb(
                &path,
                &device,
                argument(&args, "rgb")?,
            )),
            _ => unreachable!(),
        })
        .await
        .map_err(|error| error.to_string())??;
        #[cfg(target_os = "android")]
        if matches!(self.operation, SetLampPower | SaveLampConfig) {
            use tauri_plugin_tv_python::TvPythonExt;
            if let Some(app) = &controller.app {
                let _ = app.tv_python().refresh_widgets();
            }
        }
        Ok(reply)
    }

    async fn execute_app(&self, app: AppHandle) -> Result<Value, String> {
        use Operation::*;
        let args = &self.args;
        macro_rules! arg {
            ($key:literal) => {
                argument(args, $key)?
            };
        }
        match self.operation {
            ApiStatus => value(server::api_status(app).await),
            RotateApiToken => value(server::rotate_api_token(app)),
            RelayStatus => value(server::relay_status(app).await),
            SaveRelaySettings => value(server::save_relay_settings(app, arg!("settings"))),
            StartupSettings => value(autostart::startup_settings(app).await),
            SetOpenAtLogin => value(autostart::set_open_at_login(app, arg!("enabled")).await),
            SetReceiverAtBoot => value(autostart::set_receiver_at_boot(app, arg!("enabled")).await),
            CheckAppUpdate => value(updates::check_app_update(app, arg!("force")).await),
            DownloadAppUpdate => value(updates::download_app_update(app, arg!("version")).await),
            ListDevices => value(config::list_devices(app)),
            DeviceConfigNotices => value(config::device_config_notices(app)),
            ReorderDevice => value(config::reorder_device(
                app,
                arg!("deviceId"),
                arg!("targetId"),
            )),
            RenameDevice => value(config::rename_device(app, arg!("deviceId"), arg!("name"))),
            RemoveDevice => value(config::remove_device(app, arg!("deviceId"))),
            GetFrogSettings => value(frog::get_frog_settings(app, arg!("deviceId"))),
            SaveFrog => {
                value(frog::save_frog(app, arg!("deviceId"), arg!("name"), arg!("settings")).await)
            }
            FrogPeerState => value(frog::frog_peer_state(app, arg!("deviceId")).await),
            FrogPeerPower => {
                value(frog::frog_peer_power(app, arg!("deviceId"), arg!("action")).await)
            }
            GetConfig => value(tv::get_config(app, arg!("deviceId"))),
            SaveConfig => value(tv::save_config(app, arg!("deviceId"), arg!("config"))),
            GetState => value(tv::get_state(app, arg!("deviceId")).await),
            TvStatus => value(tv::tv_status(app, arg!("deviceId")).await),
            SetVolume => value(tv::set_volume(app, arg!("deviceId"), arg!("volume")).await),
            SetOutput => value(tv::set_output(app, arg!("deviceId"), arg!("output")).await),
            GetPairedDevices => value(tv::get_paired_devices(app, arg!("deviceId")).await),
            ConnectHeadphones => value(tv::connect_headphones(app, arg!("deviceId")).await),
            RemoteButton => value(tv::remote_button(app, arg!("deviceId"), arg!("button")).await),
            AddPolarisKettle => value(
                polaris_kettle::add_polaris_kettle(app, arg!("name"), arg!("ip"), arg!("share"))
                    .await,
            ),
            PolarisKettle => {
                value(polaris_kettle::polaris_kettle(app, arg!("deviceId"), arg!("action")).await)
            }
            SaveRobotVacuum => value(robot_vacuum::save(&config::path(&app)?, arg!("deviceId"), arg!("name"), arg!("address"), arg!("device_id"), arg!("token"))),
            RobotVacuum => value(robot_vacuum::state(&config::path(&app)?, &argument::<String>(args, "deviceId")?)),
            GetRobotVacuumConfig => value(robot_vacuum::read_config(&config::path(&app)?, &argument::<String>(args, "deviceId")?)),
            SetRobotVacuumConfig => value(robot_vacuum::write_config(&config::path(&app)?, &argument::<String>(args, "deviceId")?, arg!("name"), arg!("address"), arg!("device_id"), arg!("token"))),
            SetKettleQuickTemperatures => value(polaris_kettle::set_kettle_quick_temperatures(
                app,
                arg!("deviceId"),
                arg!("temperatures"),
            )),
            DiscoverDevices => value(discovery::discover_devices(app).await),
            ProbeDevice => value(discovery::probe_device(app, arg!("ip")).await),
            FinishManualLamp => value(
                setup::finish_manual_lamp(
                    app,
                    arg!("name"),
                    arg!("ip"),
                    arg!("deviceId"),
                    arg!("token"),
                )
                .await,
            ),
            BeginXiaomiSetup => value(
                setup::begin_xiaomi_setup(
                    app.clone(),
                    app.state(),
                    arg!("username"),
                    arg!("password"),
                    arg!("region"),
                )
                .await,
            ),
            SubmitXiaomiCaptcha => {
                value(setup::submit_xiaomi_captcha(app.clone(), app.state(), arg!("code")).await)
            }
            SubmitXiaomiEmail => {
                value(setup::submit_xiaomi_email(app.clone(), app.state(), arg!("code")).await)
            }
            FinishCloudLamp => value(
                setup::finish_cloud_lamp(
                    app.clone(),
                    app.state(),
                    arg!("name"),
                    arg!("ip"),
                    arg!("deviceId"),
                )
                .await,
            ),
            UseXiaomiAccount => {
                value(setup::use_xiaomi_account(app.clone(), app.state(), arg!("userId")).await)
            }
            ListXiaomiAccounts => value(config::list_xiaomi_accounts(app)),
            RemoveXiaomiAccount => value(config::remove_xiaomi_account(app, arg!("userId"))),
            CheckXiaomiAccount => value(setup::check_xiaomi_account(app, arg!("userId")).await),
            PairNewTv => value(setup::pair_new_tv(app.clone(), app.state(), arg!("ip")).await),
            FinishNewTv => value(setup::finish_new_tv(
                app.clone(),
                app.state(),
                arg!("name"),
                arg!("ip"),
                arg!("rootPrivateKey"),
            )),
            CancelDeviceSetup => value(setup::cancel_device_setup(app.state())),
            DeviceExecutors | SetDefaultDeviceExecutor | SetDeviceExecutorMode | GetLampConfig | SaveLampConfig | GetLampState
            | SetLampPower | SetLampBrightness | SetLampTemperature | SetLampRgb | AddPixel
            | UpdatePixel | PixelStatus | PixelInbox | PixelSendSms | PixelArm | PixelAudio
            | PixelEnd | Intelpark | GateNumber | SaveBoschDishwasher | SetBoschQuickPrograms | BoschDishwasher => unreachable!(),
        }
    }
}

pub(super) async fn route(
    controller: &Controller,
    local: Uuid,
    call: Call,
    incoming: bool,
) -> ApiResult<Value> {
    use Operation::*;
    // Editing saved configuration is local. The executor is used for device
    // commands and explicit setup, while config sync distributes local edits.
    if matches!(call.operation,
        Intelpark | GateNumber | GetLampConfig | SaveLampConfig | GetConfig | SaveConfig
        | UpdatePixel | SetKettleQuickTemperatures | SetBoschQuickPrograms)
        || (matches!(call.operation, SaveBoschDishwasher) && call.args["deviceId"].is_string())
    {
        return call.execute(controller, local).await;
    }
    let config = controller.settings()?;
    let target = if let Some(target) = call.executor {
        Some(target.into())
    } else if incoming {
        None
    } else if let Some(id) = call.device_id() {
        Controller::device_target(&config, id, local).await?
    } else {
        None
    };
    let target = target.filter(|target| target.id != local);
    let Some(target) = target else {
        return call.execute(controller, local).await;
    };
    if incoming {
        return Err(ApiError(
            StatusCode::CONFLICT,
            "The request reached a different executor".into(),
        ));
    }
    execute_at(controller, &config, target, call).await
}

async fn execute_at(
    controller: &Controller,
    config: &config::AppConfig,
    target: super::Executor,
    mut call: Call,
) -> ApiResult<Value> {
    let peer = super::peer_for(config, target.id).map_err(device_error)?;
    call.executor = Some(target.id);
    let body = Bytes::from(serde_json::to_vec(&call).map_err(internal)?);
    let api = PeerClient::new(peer).map_err(device_error)?;
    let reply = api
        .request(Method::POST, "/v1/operations", client::json_headers(), body, target.route)
        .await
        .map_err(device_error)?;
    let status = reply.status;
    let result: Value = reply.decode().map_err(|error| ApiError(status, error))?;
    let saved = call.saved_device_ids(&result);
    if !saved.is_empty() {
        // Copy only the affected entries. Each executor keeps its own account and API settings.
        let snapshot = api
            .request(Method::GET, "/v1/config", Default::default(), Bytes::new(), target.route)
            .await
            .map_err(device_error)?;
        if !snapshot.status.is_success() {
            return Err(ApiError(
                snapshot.status,
                "The operation succeeded, but the saved device could not be refreshed".into(),
            ));
        }
        let toml = std::str::from_utf8(&snapshot.body).map_err(internal)?;
        let remote = config::parse(toml).map_err(internal)?;
        config::update_file(&controller.config_path, |store| {
            for id in &saved {
                let entry = remote.device(id)?.clone();
                if let Some(existing) = store.devices.iter_mut().find(|device| device.id == *id) {
                    if (store.device_executor, store.device_executor_mode)
                        != (config.device_executor, config.device_executor_mode)
                        && call.device_id().is_some()
                    {
                        return Err("Device controller changed before the remote settings could be saved".into());
                    }
                    if let Ok(before) = config.device(id) {
                        call.refresh_saved_settings(before, existing, entry)?;
                    }
                } else if config.device(id).is_err() {
                    store.devices.push(entry);
                }
            }
            Ok(())
        })
        .map_err(internal)?;
    }
    Ok(result)
}

#[tauri::command]
pub(crate) async fn frog_operation(app: AppHandle, call: Call) -> Result<Value, String> {
    let controller = server::app_controller(&app)?;
    let (local, _) = server::local_identity(&controller.config_path)?;
    route(&controller, local, call, false)
        .await
        .map_err(|error| error.1)
}

pub(super) fn device_actions(kind: &str) -> &[&'static str] {
    match kind {
        "tv" => &[
            "set_volume",
            "set_output",
            "connect_headphones",
            "remote_button",
        ],
        "polaris_kettle" => &["polaris_kettle", "set_kettle_quick_temperatures"],
        "robot_vacuum" => &["robot_vacuum"],
        "gate" => &["open_gate"],
        "pixel" => &["pixel_send_sms", "pixel_arm", "pixel_audio", "pixel_end"],
        _ => &[],
    }
}

pub(super) async fn device_state(
    controller: &Controller,
    local: Uuid,
    id: &str,
    kind: &str,
) -> ApiResult<Value> {
    let (operation, args) = match kind {
        "tv" => (Operation::GetState, json!({ "deviceId": id })),
        "bosch_dishwasher" => (Operation::BoschDishwasher, json!({ "deviceId": id })),
        "polaris_kettle" => (Operation::PolarisKettle, json!({ "deviceId": id })),
        "robot_vacuum" => (Operation::RobotVacuum, json!({ "deviceId": id })),
        "gate" => (
            Operation::Intelpark,
            json!({ "request": { "type": "gate", "deviceId": id } }),
        ),
        "pixel" => (Operation::PixelStatus, json!({ "deviceId": id })),
        _ => {
            return Err(ApiError(
                StatusCode::NOT_IMPLEMENTED,
                "State is unavailable for this device type".into(),
            ))
        }
    };
    Call {
        operation,
        args,
        executor: Some(local),
    }
    .execute(controller, local)
    .await
}

pub(super) async fn device_action(
    controller: &Controller,
    local: Uuid,
    id: &str,
    bytes: &[u8],
) -> ApiResult<Value> {
    let invalid = || ApiError(StatusCode::BAD_REQUEST, "Invalid Frog device action".into());
    let mut args: serde_json::Map<String, Value> =
        serde_json::from_slice(bytes).map_err(|_| invalid())?;
    let action = args.remove("action").ok_or_else(invalid)?;
    let name = action.as_str().ok_or_else(invalid)?;
    let config = controller.settings()?;
    let device = config
        .device(id)
        .map_err(|error| ApiError(StatusCode::NOT_FOUND, error))?;
    if !device_actions(device.settings.kind()).contains(&name) {
        return Err(ApiError(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Action is unavailable for this device".into(),
        ));
    }
    args.insert("deviceId".into(), json!(id));
    let (operation, args) = match name {
        "open_gate" => (
            Operation::Intelpark,
            json!({ "request": { "type": "open_gate", "deviceId": id } }),
        ),
        "polaris_kettle" => (
            Operation::PolarisKettle,
            json!({ "deviceId": id, "action": args.remove("command").ok_or_else(invalid)? }),
        ),
        "robot_vacuum" => (Operation::RobotVacuum, json!({ "deviceId": id, "action": args.remove("command").ok_or_else(invalid)? })),
        _ => (
            serde_json::from_value(action).map_err(|_| invalid())?,
            Value::Object(args),
        ),
    };
    Call {
        operation,
        args,
        executor: Some(local),
    }
    .execute(controller, local)
    .await
}
