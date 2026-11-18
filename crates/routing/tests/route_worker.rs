use fs_routing::policy::{
    FakePolicy, RouteError, RouteRole, RouteSupport, RouteWorker, UnsupportedPolicy,
};
use std::time::Duration;

const SHORT_TIMEOUT: Duration = Duration::from_millis(100);

fn worker(fake: &FakePolicy) -> RouteWorker {
    let policy = fake.clone();
    RouteWorker::spawn(move || policy)
}

#[test]
fn set_routes_both_roles_and_clear_restores_default() {
    let fake = FakePolicy::default();
    let worker = worker(&fake);
    assert!(matches!(worker.support(), RouteSupport::Supported(_)));
    worker.set(42, Some("headphones".into())).expect("set");
    assert_eq!(
        fake.route(42, RouteRole::Console).as_deref(),
        Some("headphones")
    );
    assert_eq!(
        fake.route(42, RouteRole::Multimedia).as_deref(),
        Some("headphones")
    );
    assert_eq!(fake.route(42, RouteRole::Communications), None);
    let routes = worker.get_many(&[42, 7]).expect("get");
    assert_eq!(routes[0].endpoint_id, Ok(Some("headphones".into())));
    assert_eq!(routes[1].endpoint_id, Ok(None));
    worker.set(42, None).expect("clear");
    assert_eq!(fake.route(42, RouteRole::Multimedia), None);
    assert_eq!(fake.route(42, RouteRole::Console), None);
}

#[test]
fn clear_all_resets_every_process() {
    let fake = FakePolicy::default();
    let worker = worker(&fake);
    worker.set(1, Some("a".into())).expect("set");
    worker.set(2, Some("b".into())).expect("set");
    worker.clear_all().expect("clear all");
    assert_eq!(fake.route(1, RouteRole::Multimedia), None);
    assert_eq!(fake.route(2, RouteRole::Console), None);
}

#[test]
fn a_process_without_audio_fails_alone() {
    let fake = FakePolicy::default();
    fake.without_audio(9);
    let worker = worker(&fake);
    let routes = worker.get_many(&[9, 10]).expect("get");
    assert!(routes[0].endpoint_id.is_err());
    assert_eq!(routes[1].endpoint_id, Ok(None));
    assert!(matches!(
        worker.set(9, Some("a".into())),
        Err(RouteError::Process(_))
    ));
    assert!(matches!(worker.support(), RouteSupport::Supported(_)));
    worker
        .set(10, Some("a".into()))
        .expect("other processes still route");
}

#[test]
fn failed_probe_is_unsupported_and_never_calls_the_policy() {
    let fake = FakePolicy::default();
    fake.fail_probe("activate: 0x80004002: No such interface supported");
    let worker = worker(&fake);
    assert_eq!(
        worker.support(),
        RouteSupport::Unsupported("activate: 0x80004002: No such interface supported".into())
    );
    assert!(worker.set(1, Some("a".into())).is_err());
    assert!(worker.get_many(&[1]).is_err());
    assert!(worker.clear_all().is_err());
    assert!(fake.calls().is_empty(), "{:?}", fake.calls());
}

#[test]
fn a_policy_error_turns_the_feature_off() {
    let fake = FakePolicy::default();
    let worker = worker(&fake);
    worker.set(1, Some("a".into())).expect("set");
    fake.fail_calls("0x80004005: Unspecified error");
    assert!(matches!(
        worker.set(2, Some("a".into())),
        Err(RouteError::Policy(_))
    ));
    assert!(matches!(worker.support(), RouteSupport::Unsupported(_)));
    let calls = fake.calls().len();
    assert!(worker.get_many(&[1]).is_err());
    assert_eq!(
        fake.calls().len(),
        calls,
        "no call after the feature is off"
    );
}

#[test]
fn a_read_error_of_the_policy_turns_the_feature_off() {
    let fake = FakePolicy::default();
    let worker = worker(&fake);
    fake.fail_calls("0x8000FFFF: Catastrophic failure");
    assert!(worker.get_many(&[1]).is_err());
    assert!(matches!(worker.support(), RouteSupport::Unsupported(_)));
}

#[test]
fn a_hung_call_times_out_as_unsupported() {
    let fake = FakePolicy::default();
    let policy = fake.clone();
    let worker = RouteWorker::spawn_with_timeout(move || policy, SHORT_TIMEOUT);
    assert!(matches!(worker.support(), RouteSupport::Supported(_)));
    fake.delay_calls(SHORT_TIMEOUT * 5);
    let error = worker.set(1, Some("a".into())).expect_err("timeout");
    assert!(error.message().contains("timed out"), "{error}");
    match worker.support() {
        RouteSupport::Unsupported(reason) => assert!(reason.contains("timed out")),
        other => panic!("{other:?}"),
    }
}

#[test]
fn unsupported_policy_reports_its_reason() {
    let worker = RouteWorker::spawn(|| UnsupportedPolicy("only on Windows".into()));
    assert_eq!(
        worker.support(),
        RouteSupport::Unsupported("only on Windows".into())
    );
}
