mod autostart;
mod cloud;
mod config;
mod devices;
mod discovery;
mod frog_api;
mod setup;
mod updates;
#[cfg(target_os = "android")]
mod widget;

use devices::bedside_lamp;
use devices::{frog, gate, gate_media, pixel, polaris_kettle, tv};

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
        .manage(gate_media::Media::default())
        .manage(frog_api::ApiState::default())
        .setup(|app| {
            tauri::async_runtime::spawn(frog_api::start(app.handle().clone()));
            Ok(())
        })
        .manage(polaris_kettle::Sessions::default())
        .register_asynchronous_uri_scheme_protocol("gate-media", |context, request, responder| {
            let app = context.app_handle().clone();
            tauri::async_runtime::spawn(async move {
                responder.respond(gate_media::serve(&app, request).await);
            });
        });
    #[cfg(not(target_os = "android"))]
    let builder = builder
        .plugin(tauri_plugin_shell::init())
        .manage(tv::AppState::default());
    #[cfg(target_os = "android")]
    let builder = builder.plugin(tauri_plugin_tv_python::init()).manage(tv::AppState::default());
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    let builder = builder.plugin(autostart_plugin());
    let builder = builder.manage(setup::SetupState::default());
    let builder = builder.invoke_handler(tauri::generate_handler![
        updates::check_app_update,
        autostart::startup_settings,
        autostart::set_open_at_login,
        autostart::set_receiver_at_boot,
        updates::download_app_update,
        config::list_devices,
        config::device_config_notices,
        pixel::add_pixel,
        pixel::update_pixel,
        pixel::pixel_status,
        pixel::pixel_inbox,
        pixel::pixel_send_sms,
        pixel::pixel_arm,
        pixel::pixel_audio,
        pixel::pixel_end,
        frog::get_frog_settings,
        frog::save_frog,
        frog::frog_peer_state,
        frog::frog_peer_power,
        frog_api::server::api_status,
        frog_api::server::copy_api_token,
        frog_api::server::rotate_api_token,
        config::reorder_device,
        gate::intelpark,
        config::list_xiaomi_accounts,
        config::remove_xiaomi_account,
        setup::check_xiaomi_account,
        discovery::discover_devices,
        discovery::probe_device,
        polaris_kettle::add_polaris_kettle,
        polaris_kettle::polaris_kettle,
        polaris_kettle::set_kettle_quick_temperatures,
        config::remove_device,
        config::rename_device,
        config::export_config_to_clipboard,
        config::import_config_from_clipboard,
        setup::finish_manual_lamp,
        setup::begin_xiaomi_setup,
        setup::submit_xiaomi_captcha,
        setup::submit_xiaomi_email,
        setup::finish_cloud_lamp,
        setup::use_xiaomi_account,
        setup::pair_new_tv,
        setup::finish_new_tv,
        setup::cancel_device_setup,
        tv::get_config,
        tv::save_config,
        tv::get_state,
        tv::set_volume,
        tv::set_output,
        tv::get_paired_devices,
        tv::connect_headphones,
        tv::remote_button,
        bedside_lamp::get_lamp_config,
        bedside_lamp::save_lamp_config,
        bedside_lamp::get_lamp_state,
        bedside_lamp::set_lamp_power,
        bedside_lamp::set_lamp_brightness,
        bedside_lamp::set_lamp_temperature,
        bedside_lamp::set_lamp_rgb,
    ]);
    builder
        .run(app_context())
        .expect("error while running Frog");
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
