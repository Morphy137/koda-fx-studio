#![cfg(windows)]

use fs_routing::{WindowsBackend, Worker};

#[test]
#[ignore = "requires active Windows audio endpoints; run with cargo test -p fs-routing --test windows_sessions -- --ignored --nocapture"]
fn windows_worker_can_enumerate_render_sessions() {
    let worker = Worker::spawn(WindowsBackend);
    let hidden = worker
        .refresh_identity()
        .expect("collect hidden identities");
    assert!(hidden.iter().all(|session| session.level == 0.0));
    worker.set_active(true).unwrap();
    let sessions = worker
        .refresh()
        .expect("enumerate Windows audio sessions")
        .unwrap();
    eprintln!("enumerated {} sessions", sessions.len());
    let icons = sessions
        .iter()
        .filter(|session| session.icon_png.is_some())
        .count();
    eprintln!("sessions with icons: {icons}");
    assert!(
        icons > 0,
        "requires at least one accessible application icon"
    );
    for session in sessions {
        assert!(!session.endpoint_id.is_empty());
        assert!(!session.instance_id.is_empty());
        assert!(!session.endpoint_name.is_empty());
        assert!((0.0..=1.0).contains(&session.level));
        if let Some(icon) = session.icon_png {
            assert!(icon.starts_with(b"\x89PNG\r\n\x1a\n"));
        }
        if let Some(executable) = session.executable {
            assert!(!executable.contains(['\\', '/']));
        }
    }
    worker.set_active(false).unwrap();
    assert!(worker.refresh().unwrap().is_none());
    assert!(
        worker
            .refresh_identity()
            .unwrap()
            .iter()
            .all(|session| session.level == 0.0)
    );
}
