mod app_profiles;
mod audio;
mod autostart;
mod device_info;
mod diagnostics;
mod first_run;
mod impulse_response;
mod installer_handoff;
mod logging;
mod mic_hardware;
mod notices;
mod offload;
mod preferences;
mod presets;
mod shortcuts;
mod soundboard;
mod stream_safe;
mod tray;
mod window;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use fs_core_service::{AppInfo, AudioService};
use tauri::{App, AppHandle, Manager, RunEvent};

/// Name of the folder inside the roaming configuration directory (`%APPDATA%` on Windows).
const DATA_DIR_NAME: &str = "KodaFX";
/// Folder name used before the app was renamed; its contents are moved to [`DATA_DIR_NAME`].
const LEGACY_DATA_DIR_NAME: &str = "FifineStudio";
/// Notice code: the data directory could not be determined, so nothing will be saved.
const NOTICE_SETTINGS_UNAVAILABLE: &str = "settings_unavailable";
/// Notice code: the engine could not be started automatically at launch.
const NOTICE_ENGINE_AUTOSTART_FAILED: &str = "engine_autostart_failed";
/// Notice code: the start with Windows entry could not be brought in line with the settings.
const NOTICE_LAUNCH_AT_LOGIN_FAILED: &str = "launch_at_login_failed";

/// What the load of the settings produced, handed to the setup hook (which runs once the event
/// loop is up and is the first place where windows and the tray can be touched).
struct Startup {
    storage_notices: Vec<fs_core_service::StorageNotice>,
    storage_available: bool,
}

type StartupSlot = Arc<Mutex<Option<Startup>>>;

/// Returns static application metadata to the UI.
#[tauri::command]
fn app_info() -> AppInfo {
    AppInfo::current()
}

/// The folder of the settings and the user presets, if the system tells where it is.
fn data_dir(app: &App) -> Option<PathBuf> {
    let base = app.path().config_dir().ok()?;
    let current = base.join(DATA_DIR_NAME);
    let legacy = base.join(LEGACY_DATA_DIR_NAME);
    if !current.exists() && legacy.exists() && std::fs::rename(&legacy, &current).is_err() {
        // Could not move it: keep using the old folder so the settings and presets are not lost.
        return Some(legacy);
    }
    Some(current)
}

/// Loads the settings and manages the service, the notices and the tray cache. Done before the
/// event loop starts, so no command can run without its state. Returns the notices of the load.
fn manage_state(app: &App) -> Vec<fs_core_service::StorageNotice> {
    let (service, storage_notices, storage_available) = match data_dir(app) {
        Some(dir) => {
            let (mut service, notices) = AudioService::open(&dir);
            installer_handoff::consume(&dir, &mut service);
            (service, notices, true)
        }
        None => (AudioService::new(), Vec::new(), false),
    };
    app.manage(Mutex::new(service));
    app.manage(notices::Notices::default());
    app.manage(shortcuts::ShortcutsRuntime::default());
    app.manage(stream_safe::StreamSafeRuntime::default());
    app.manage(mic_hardware::MicHardwareRuntime::default());
    app.manage(tray::TrayCache::default());
    app.manage(app_profiles::AppProfilesState::default());
    app.manage(window::WindowRuntime::default());
    app.manage(offload::Offload::spawn());
    if !storage_available {
        tracing::warn!(
            "the roaming configuration directory is unknown: settings will not be saved"
        );
    }
    storage_notices
}

/// Creates the tray, restores the window's bounds and shows it unless the application starts
/// minimised or was launched by Windows at sign-in, starts the engine if asked to (or as the last
/// session left it) and begins publishing.
fn start_application(app: &AppHandle, startup: &Startup) {
    let Startup {
        storage_notices,
        storage_available,
    } = startup;
    for notice in storage_notices {
        notices::raise_storage(app, notice);
    }
    if !storage_available {
        notices::raise(app, NOTICE_SETTINGS_UNAVAILABLE);
    }
    let (behavior, start_engine) = {
        let service = app.state::<Mutex<AudioService>>();
        let guard = audio::lock(&service);
        (guard.behavior(), guard.should_start_engine_on_launch())
    };
    window::remember_close_to_tray(app, behavior.close_to_tray);
    if let Err(error) = autostart::apply(app, behavior.launch_at_login) {
        notices::raise_failure(app, NOTICE_LAUNCH_AT_LOGIN_FAILED, &error);
    }
    let launched_at_login = autostart::launched_at_login();
    let tray_created = match tray::create(app) {
        Ok(()) => true,
        Err(error) => {
            tracing::error!(%error, "could not create the tray icon");
            false
        }
    };
    window::restore_geometry(app);
    let start_hidden = behavior.start_minimized || launched_at_login;
    // Without a tray icon a hidden window could never be brought back.
    if !start_hidden || !tray_created {
        window::show_main(app);
    }
    audio::spawn_publisher(app.clone());
    stream_safe::spawn_publisher(app.clone());
    mic_hardware::spawn_publisher(app.clone());
    app_profiles::spawn_watcher(app.clone());
    shortcuts::init_from_service(app);
    soundboard::init(app);
    if start_engine {
        start_engine_in_background(app.clone());
    }
}

/// Starts the engine without delaying the window; a failure becomes a notice.
fn start_engine_in_background(app: AppHandle) {
    thread::spawn(move || {
        let result = audio::lock(&app.state::<Mutex<AudioService>>()).start();
        if let Err(error) = result {
            tracing::warn!(%error, "the engine could not be started at launch");
            notices::raise_failure(&app, NOTICE_ENGINE_AUTOSTART_FAILED, &error);
        }
        tray::sync(&app);
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let logging = logging::init();
    let startup: StartupSlot = Arc::default();
    let setup_slot = Arc::clone(&startup);
    let app = tauri::Builder::default()
        // Must be first: a second launch must reach the running instance before anything else.
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            // Koda FX Setup asks the running instance to quit before it replaces the files.
            // This callback runs on the event loop thread and quitting waits for the service lock.
            if window::is_quit_launch(&args) {
                let handle = app.clone();
                offload::run(app, move || window::quit(&handle));
                return;
            }
            // A sign-in launch while the application already runs must not pop the window up.
            if !autostart::is_autostart_launch(&args) {
                window::show_main(app);
            }
        }))
        .plugin(autostart::plugin())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(shortcuts::handle_event)
                .build(),
        )
        .on_window_event(window::on_window_event)
        .setup(move |app| {
            // `--quit` with no instance running: there is nothing to quit.
            if window::is_quit_launch(std::env::args()) {
                app.handle().exit(0);
                return Ok(());
            }
            let taken = setup_slot
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            if let Some(startup) = taken {
                start_application(app.handle(), &startup);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            app_profiles::app_profiles_get,
            app_profiles::app_profiles_set,
            app_profiles::app_profiles_status,
            app_profiles::app_profiles_running_apps,
            diagnostics::diagnostics_open_logs,
            diagnostics::diagnostics_report,
            device_info::device_mic_info,
            first_run::first_run_status,
            first_run::first_run_update,
            first_run::first_run_restart_setup,
            first_run::first_run_open_download_page,
            first_run::first_run_find_pack,
            first_run::first_run_pick_pack,
            first_run::first_run_install,
            first_run::first_run_restart_windows,
            stream_safe::stream_safe_set_visible,
            stream_safe::stream_safe_snapshot,
            stream_safe::stream_safe_communications_get,
            stream_safe::stream_safe_communications_set,
            stream_safe::stream_safe_toggle_mode,
            stream_safe::stream_safe_open_recording_devices,
            stream_safe::stream_safe_routing_status,
            stream_safe::stream_safe_routing_targets,
            stream_safe::stream_safe_routing_get,
            stream_safe::stream_safe_routing_set,
            stream_safe::stream_safe_routing_clear,
            stream_safe::stream_safe_routing_clear_all,
            mic_hardware::mic_hardware_get,
            mic_hardware::mic_hardware_set_level_db,
            mic_hardware::mic_hardware_set_muted,
            audio::audio_list_devices,
            audio::audio_start,
            audio::audio_stop,
            audio::audio_snapshot,
            audio::audio_apply_settings,
            audio::audio_set_monitor_enabled,
            audio::audio_set_monitor_gain_db,
            audio::audio_set_feedback_auto_duck,
            audio::audio_acknowledge_feedback,
            audio::audio_set_input_gain_db,
            audio::audio_describe_params,
            audio::audio_param_values,
            audio::audio_set_param,
            audio::audio_set_params,
            audio::audio_list_presets,
            audio::audio_apply_preset,
            audio::audio_gate_learn,
            audio::audio_eq_response,
            audio::audio_set_muted,
            audio::audio_get_chain_order,
            audio::audio_set_chain_order,
            audio::audio_set_visualizer,
            audio::audio_visual_layout,
            audio::audio_list_characters,
            audio::audio_character_save,
            audio::audio_character_save_active,
            audio::audio_character_rename,
            audio::audio_character_delete,
            audio::audio_characters_restore_factory,
            audio::audio_apply_character,
            audio::audio_next_character,
            audio::audio_prev_character,
            audio::audio_set_fx_enabled,
            audio::audio_radio_ptt_start,
            audio::audio_radio_ptt_end,
            audio::audio_bleep_start,
            audio::audio_bleep_end,
            audio::shortcuts_get,
            audio::shortcuts_set,
            audio::shortcuts_reset,
            presets::audio_presets_list,
            presets::audio_preset_save,
            presets::audio_preset_overwrite,
            presets::audio_preset_rename,
            presets::audio_preset_delete,
            presets::audio_preset_export,
            presets::audio_preset_import,
            presets::audio_presets_restore_factory,
            impulse_response::ir_list,
            impulse_response::ir_add,
            impulse_response::ir_replace,
            impulse_response::ir_remove,
            preferences::behavior_get,
            preferences::behavior_update,
            preferences::ui_prefs_get,
            preferences::ui_prefs_set,
            preferences::app_quit,
            notices::app_notices,
            soundboard::soundboard_list,
            soundboard::soundboard_pick_files,
            soundboard::soundboard_add,
            soundboard::soundboard_remove,
            soundboard::soundboard_rename,
            soundboard::soundboard_reorder,
            soundboard::soundboard_set_volume,
            soundboard::soundboard_set_trim,
            soundboard::soundboard_set_mode,
            soundboard::soundboard_set_colour,
            soundboard::soundboard_set_shortcut,
            soundboard::soundboard_reload,
            soundboard::soundboard_trigger,
            soundboard::soundboard_toggle,
            soundboard::soundboard_stop,
            soundboard::soundboard_stop_all,
            soundboard::soundboard_playback,
            soundboard::soundboard_mix_get,
            soundboard::soundboard_mix_set,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application");

    app.manage(logging);
    let storage_available = data_dir(&app).is_some();
    let storage_notices = manage_state(&app);
    *startup.lock().unwrap_or_else(PoisonError::into_inner) = Some(Startup {
        storage_notices,
        storage_available,
    });

    app.run(|handle, event| {
        if matches!(event, RunEvent::Exit) {
            stream_safe::shutdown(handle);
            mic_hardware::shutdown(handle);
            shortcuts::shutdown(handle);
            audio::shutdown(&handle.state::<Mutex<AudioService>>());
            tracing::info!("Koda FX exited");
        }
    });
}
