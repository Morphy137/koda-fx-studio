use fs_routing::{Backend, Observations, Session, Worker};

#[test]
fn observations_preserve_distinct_role_results_on_worker() {
    struct Roles;
    impl Backend for Roles {
        fn snapshot(&mut self) -> Result<Vec<Session>, String> {
            Err("snapshot failed".into())
        }
        fn observations(&mut self) -> Observations {
            Observations {
                console: Ok("console-id".into()),
                communications: Err("HRESULT 0x80070490".into()),
                enumeration_failures: vec!["endpoint X: E_FAIL".into()],
            }
        }
    }
    let worker = Worker::spawn(Roles);
    let roles = worker.observations().unwrap();
    assert_eq!(roles.console.as_deref(), Ok("console-id"));
    assert_eq!(roles.communications.unwrap_err(), "HRESULT 0x80070490");
    assert_eq!(roles.enumeration_failures, ["endpoint X: E_FAIL"]);
    assert_eq!(
        worker.refresh_identity().unwrap_err(),
        "identity-only snapshots unsupported by backend"
    );
    worker.set_active(true).unwrap();
    assert_eq!(worker.refresh().unwrap_err(), "snapshot failed");
}
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

struct Fake(Arc<AtomicUsize>);
impl Backend for Fake {
    fn snapshot(&mut self) -> Result<Vec<Session>, String> {
        self.0.fetch_add(10, Ordering::SeqCst);
        Ok(vec![])
    }
    fn snapshot_identity(&mut self) -> Result<Vec<Session>, String> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(vec![])
    }
}

#[test]
fn refresh_only_calls_backend_while_active() {
    let calls = Arc::new(AtomicUsize::new(0));
    let worker = Worker::spawn(Fake(calls.clone()));
    assert_eq!(worker.refresh().unwrap(), None);
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    worker.set_active(true).unwrap();
    assert!(worker.refresh().unwrap().is_some());
    worker.set_active(false).unwrap();
    assert_eq!(worker.refresh().unwrap(), None);
    assert_eq!(calls.load(Ordering::SeqCst), 10);
}

#[test]
fn identity_refresh_works_while_hidden_without_meter_reads() {
    let calls = Arc::new(AtomicUsize::new(0));
    let worker = Worker::spawn(Fake(calls.clone()));
    assert!(worker.refresh_identity().unwrap().is_empty());
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    worker.set_active(true).unwrap();
    worker.refresh().unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 11);
}
