mod audio;

use std::sync::Mutex;

use fs_core_service::{AppInfo, AudioService};
use tauri::{Manager, RunEvent};

/// Returns static application metadata to the UI.
#[tauri::command]
fn app_info() -> AppInfo {
    AppInfo::current()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(Mutex::new(AudioService::new()))
        .setup(|app| {
            audio::spawn_publisher(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            audio::audio_list_devices,
            audio::audio_start,
            audio::audio_stop,
            audio::audio_snapshot,
            audio::audio_apply_settings,
            audio::audio_set_monitor_enabled,
            audio::audio_set_monitor_gain_db,
            audio::audio_set_input_gain_db,
            audio::audio_describe_params,
            audio::audio_param_values,
            audio::audio_set_param,
            audio::audio_set_params,
            audio::audio_list_presets,
            audio::audio_apply_preset,
            audio::audio_gate_learn,
            audio::audio_eq_response,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application");

    app.run(|handle, event| {
        if matches!(event, RunEvent::Exit) {
            audio::stop_engine(&handle.state::<Mutex<AudioService>>());
        }
    });
}
