//! An in-memory [`VolumeBackend`] for tests of this crate and of the services built on it.

use std::sync::{Arc, Mutex, PoisonError};

use crate::level::{MicLevel, VolumeRange};
use crate::worker::{Binding, ChangeNotifier, MicVolumeError, VolumeBackend};

/// The range the fake reports.
pub const FAKE_RANGE: VolumeRange = VolumeRange {
    min_db: -20.0,
    max_db: 20.0,
    step_db: 0.5,
};

struct State {
    supported: bool,
    level: MicLevel,
    notifier: Option<ChangeNotifier>,
    binds: Vec<String>,
}

pub struct FakeBackend {
    state: Arc<Mutex<State>>,
}

/// Lets a test act as "Windows": change the level behind the app's back, hide the volume
/// control, and see which endpoints were bound.
#[derive(Clone)]
pub struct FakeHandle {
    state: Arc<Mutex<State>>,
}

fn lock(state: &Mutex<State>) -> std::sync::MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl FakeBackend {
    pub fn new() -> (Self, FakeHandle) {
        let state = Arc::new(Mutex::new(State {
            supported: true,
            level: MicLevel {
                db: 0.0,
                scalar: 0.5,
                muted: false,
            },
            notifier: None,
            binds: Vec::new(),
        }));
        (
            Self {
                state: Arc::clone(&state),
            },
            FakeHandle { state },
        )
    }
}

impl FakeHandle {
    pub fn set_supported(&self, supported: bool) {
        lock(&self.state).supported = supported;
    }

    /// A change made by someone else; calls the notifier like the Windows callback would.
    pub fn change_externally(&self, db: f32, muted: bool) {
        let notifier = {
            let mut state = lock(&self.state);
            state.level = level_for(db, muted);
            state.notifier.clone()
        };
        if let Some(notify) = notifier {
            notify();
        }
    }

    /// The notifier of the current binding.
    pub fn notifier(&self) -> Option<ChangeNotifier> {
        lock(&self.state).notifier.clone()
    }

    pub fn binds(&self) -> Vec<String> {
        lock(&self.state).binds.clone()
    }
}

fn level_for(db: f32, muted: bool) -> MicLevel {
    MicLevel {
        db,
        scalar: FAKE_RANGE.to_fraction(db),
        muted,
    }
}

impl VolumeBackend for FakeBackend {
    fn bind(
        &mut self,
        endpoint_id: &str,
        notify: ChangeNotifier,
    ) -> Result<Binding, MicVolumeError> {
        let mut state = lock(&self.state);
        state.binds.push(endpoint_id.to_owned());
        if !state.supported {
            state.notifier = None;
            return Err(MicVolumeError::Unsupported("fake".into()));
        }
        state.notifier = Some(notify);
        Ok(Binding {
            range: FAKE_RANGE,
            level: state.level,
        })
    }

    fn unbind(&mut self) {
        lock(&self.state).notifier = None;
    }

    fn read(&mut self) -> Result<MicLevel, MicVolumeError> {
        Ok(lock(&self.state).level)
    }

    fn set_db(&mut self, db: f32) -> Result<(), MicVolumeError> {
        let mut state = lock(&self.state);
        state.level = level_for(db, state.level.muted);
        Ok(())
    }

    fn set_muted(&mut self, muted: bool) -> Result<(), MicVolumeError> {
        lock(&self.state).level.muted = muted;
        Ok(())
    }
}
