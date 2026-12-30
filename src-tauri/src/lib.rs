mod autostart;
mod cloud;
#[cfg(desktop)]
mod codex;
mod config;
mod devices;
mod discovery;
mod frog_api;
mod setup;
mod updates;
#[cfg(target_os = "android")]
mod widget;

use devices::{gate, gate_media, polaris_kettle};
use tauri::Manager;

#[tauri::command]
fn open_pixel_host_settings(_app: tauri::AppHandle) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        use tauri_plugin_tv_python::TvPythonExt;
        _app.tv_python().open_pixel_host_settings().map_err(|error| error.to_string())
    }
    #[cfg(not(target_os = "android"))]
    Err("Pixel hosting requires Android".into())
}

fn app_context() -> tauri::Context<tauri::Wry> {
    tauri::generate_context!()
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn autostart_plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, None)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_opener::init())
        .manage(std::sync::Arc::new(gate_media::Media::default()))
        .manage(frog_api::ApiState::default())
        .manage(devices::qingping::Subscriptions::default())
        .setup(|app| {
            tauri::async_runtime::spawn(devices::qingping::monitor(app.handle().clone()));
            tauri::async_runtime::spawn(frog_api::start(app.handle().clone()));
            Ok(())
        })
        .manage(polaris_kettle::Sessions::default())
        .register_asynchronous_uri_scheme_protocol("gate-media", |context, request, responder| {
            let app = context.app_handle().clone();
            tauri::async_runtime::spawn(async move {
                let media = app.state::<std::sync::Arc<gate_media::Media>>();
                responder.respond(gate_media::serve(media.inner(), request).await);
            });
        });
    #[cfg(target_os = "android")]
    let builder = builder.plugin(tauri_plugin_tv_python::init());
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    let builder = builder.plugin(autostart_plugin());
    let builder = builder.manage(setup::SetupState::default());
    let builder = builder.invoke_handler(tauri::generate_handler![
        frog_api::operations::frog_operation,
        frog_api::server::device_control_path,
        #[cfg(desktop)]
        codex::codex_stop_gui,
        #[cfg(desktop)]
        codex::codex_start_gui,
        #[cfg(desktop)]
        codex::codex_switch_account_and_relaunch,
        #[cfg(desktop)]
        codex::codex_get_cli_overview,
        #[cfg(desktop)]
        codex::codex_switch_account,
        #[cfg(desktop)]
        codex::codex_remove_accounts,
        #[cfg(desktop)]
        codex::codex_start_login,
        #[cfg(desktop)]
        codex::codex_run_import,
        #[cfg(desktop)]
        codex::codex_export_accounts,
        #[cfg(desktop)]
        codex::t3::codex_t3_export,
        #[cfg(desktop)]
        codex::t3::codex_t3_setup,
        #[cfg(desktop)]
        codex::t3::codex_t3_open,
        #[cfg(desktop)]
        codex::codex_set_auto_switch,
        #[cfg(desktop)]
        codex::codex_set_auto_switch_thresholds,
        #[cfg(desktop)]
        codex::codex_set_api_mode,
        #[cfg(desktop)]
        codex::codex_clean_accounts,
        #[cfg(desktop)]
        codex::codex_get_command_help,
        #[cfg(desktop)]
        codex::codex_run_raw_command,
        open_pixel_host_settings,
        frog_api::server::copy_api_token,
        config::export_config_to_clipboard,
        config::import_config_from_clipboard,
        config::full_sync::config_sync_status,
        config::full_sync::configure_config_sync,
        gate::copy_text,
        gate::dial_phone,
        devices::openwrt::get_openwrt_settings,
        devices::openwrt::save_openwrt,
        devices::openwrt::openwrt_state,
        devices::qingping::qingping_status,
        devices::qingping::qingping_settings,
        devices::qingping::save_qingping,
    ]);
    builder
        .run(app_context())
        .expect("error while running Frog");
}


/// Connect and save a dishwasher using a private profile supplied on standard input.
pub fn import_bosch_profile(path: std::path::PathBuf, name: String, address: String) -> Result<(), String> {
    use std::io::Read;
    const LIMIT: usize = 2_000_000;
    let mut profile = String::new();
    std::io::stdin().take(LIMIT as u64 + 1).read_to_string(&mut profile)
        .map_err(|_| "Could not read the Home Connect profile")?;
    if profile.len() > LIMIT {
        return Err("The profile file exceeds 2 MB".into());
    }
    devices::bosch_dishwasher::save(&path, None, name, address, Some(profile)).map(|_| ())
}

pub fn run_headless(path: std::path::PathBuf) -> Result<(), String> {
    tauri::async_runtime::block_on(frog_api::server::run_headless(path))
}

#[cfg(target_os = "windows")]
pub fn run_lan_receiver(path: std::path::PathBuf) {
    if let Some(directory) = path.parent() {
        tauri::async_runtime::block_on(frog_api::run_background(directory.join("frog.toml")));
    }
}


#[cfg(target_os = "windows")]
pub fn enable_windows_startup() -> Result<(), String> {
    let mut context = app_context();
    context.config_mut().app.windows.clear();
    let app = tauri::Builder::default()
        .build(context)
        .map_err(|error| error.to_string())?;
    let handle = app.handle().clone();
    tauri::async_runtime::block_on(async {
        let open_at_login = autostart::open_at_login(&handle)?;
        autostart::set_open_at_login(handle.clone(), true).await?;
        if let Err(error) = autostart::set_receiver_at_boot(handle.clone(), true).await {
            if !open_at_login {
                let _ = autostart::set_open_at_login(handle, false).await;
            }
            return Err(error);
        }
        Ok(())
    })
}
