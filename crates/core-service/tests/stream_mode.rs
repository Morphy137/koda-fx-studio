use fs_core_service::{AudioService, PostChainConfig};

#[test]
fn stream_mode_preserves_soundboard_preferences_in_storage() {
    let dir = std::env::temp_dir().join(format!("fifine-stream-mode-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (mut service, _) = AudioService::open(&dir);
    service.toggle_stream_mode();
    service.set_soundboard_mix(PostChainConfig {
        monitor_enabled: true,
        ..PostChainConfig::default()
    });
    service.set_monitor_gain_db(-7.0);
    service.flush().unwrap();
    let (mut reopened, _) = AudioService::open(&dir);
    assert!(!reopened.snapshot().stream_mode_active);
    assert!(reopened.soundboard_mix().monitor_enabled);
    assert_eq!(reopened.settings().monitor_gain_db, -7.0);
    drop(reopened);
    drop(service);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn stream_mode_mutes_live_monitor_and_restores_latest_intent_after_restart() {
    let mut service = AudioService::new();
    let mut settings = service.settings();
    settings.capture_device_id = Some("test-missing-capture".into());
    settings.cable_device_id = Some("test-missing-cable".into());
    settings.monitor_device_id = Some("test-missing-monitor".into());
    settings.monitor_enabled = true;
    service.apply_settings(settings).unwrap();
    service.start().unwrap();
    assert!(service.snapshot().engine.unwrap().monitor_enabled);
    service.toggle_stream_mode();
    assert!(service.snapshot().stream_mode_active);
    assert!(!service.snapshot().engine.unwrap().monitor_enabled);
    assert!(service.settings().monitor_enabled);
    service.set_monitor_enabled(false);
    service.set_monitor_enabled(true);
    let settings = service.settings();
    service.apply_settings(settings).unwrap();
    assert!(!service.snapshot().engine.unwrap().monitor_enabled);
    service.stop();
    service.start().unwrap();
    assert!(!service.snapshot().engine.unwrap().monitor_enabled);
    service.toggle_stream_mode();
    assert!(!service.snapshot().stream_mode_active);
    assert!(service.snapshot().engine.unwrap().monitor_enabled);
}

#[test]
fn snapshot_reports_stream_mode_inactive_by_default() {
    let mut service = AudioService::new();
    let snapshot = serde_json::to_value(service.snapshot()).unwrap();
    assert_eq!(snapshot["stream_mode_active"], false);
}
