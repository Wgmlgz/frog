mod cloud;
mod config;
mod devices;
mod discovery;
mod setup;
mod updates;
#[cfg(target_os = "android")]
mod widget;

use devices::bedside_lamp;
use devices::{gate, gate_media, polaris_kettle, tv};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_opener::init())
        .manage(gate_media::Media::default())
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
    let builder = builder.manage(setup::SetupState::default());
    let builder = builder.invoke_handler(tauri::generate_handler![
        updates::check_app_update,
        updates::download_app_update,
        config::list_devices,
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
        .run(tauri::generate_context!())
        .expect("error while running Frog");
}
