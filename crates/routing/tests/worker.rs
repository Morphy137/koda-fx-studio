use fs_routing::{Backend, Session, Worker};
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
