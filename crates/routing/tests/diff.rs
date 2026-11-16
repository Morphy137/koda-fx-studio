use fs_routing::{Session, SessionState, diff_sessions};

fn session(id: &str, level: f32) -> Session {
    Session {
        endpoint_name: "test endpoint".to_owned(),
        endpoint_id: "device".into(),
        instance_id: id.into(),
        pid: 7,
        executable: None,
        display_name: "App".into(),
        system_sounds: false,
        icon_png: None,
        state: SessionState::Active,
        level,
    }
}

#[test]
fn diff_reports_added_changed_and_removed_by_endpoint_and_instance() {
    let old = vec![session("changed", 0.1), session("removed", 0.0)];
    let new = vec![session("changed", 0.2), session("added", 0.0)];
    let diff = diff_sessions(&old, &new);
    assert_eq!(diff.added, vec![session("added", 0.0)]);
    assert_eq!(diff.updated, vec![session("changed", 0.2)]);
    assert_eq!(diff.removed, vec![("device".into(), "removed".into())]);
}
