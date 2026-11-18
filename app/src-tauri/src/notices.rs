//! Notices: things the user should hear about that did not come from a command, such as a
//! settings file that had to be set aside or an engine that failed to start at launch.
//!
//! A notice is emitted as `app://notice` and also kept, because most of them happen before the
//! frontend is listening; the frontend reads the kept ones with `app_notices` when it starts.

use std::sync::{Mutex, PoisonError};

use fs_core_service::{ServiceError, StorageNotice};
use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, State};

const NOTICE_EVENT: &str = "app://notice";
/// Most notices kept; the oldest are dropped first.
const MAX_KEPT_NOTICES: usize = 32;

/// One notice. `code` is a key under `audio.notice.*` in the dictionaries.
#[derive(Debug, Clone, Serialize)]
pub struct AppNotice {
    /// Increases with every notice, so the frontend can ignore ones it has already shown.
    pub id: u64,
    pub code: String,
    /// Where a damaged settings file was moved, when the notice is about that.
    pub backup_path: Option<String>,
    /// A diagnostic text that is not localised.
    pub reason: Option<String>,
    /// The failure behind the notice as `{ code, message }`; `code` is a key under
    /// `audio.error.*`.
    pub error: Option<Value>,
}

/// The notices raised since launch.
#[derive(Default)]
pub struct Notices {
    kept: Mutex<Vec<AppNotice>>,
    next_id: Mutex<u64>,
}

pub type NoticeState<'a> = State<'a, Notices>;

impl Notices {
    fn push(&self, mut notice: AppNotice) -> AppNotice {
        let mut next_id = self.next_id.lock().unwrap_or_else(PoisonError::into_inner);
        *next_id += 1;
        notice.id = *next_id;
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.push(notice.clone());
        if kept.len() > MAX_KEPT_NOTICES {
            kept.remove(0);
        }
        notice
    }

    fn all(&self) -> Vec<AppNotice> {
        self.kept
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

fn blank(code: &str) -> AppNotice {
    AppNotice {
        id: 0,
        code: code.to_owned(),
        backup_path: None,
        reason: None,
        error: None,
    }
}

/// Raises a notice that carries nothing but its code.
pub fn raise(app: &AppHandle, code: &str) {
    emit(app, blank(code));
}

/// Raises a notice about a failure.
pub fn raise_failure(app: &AppHandle, code: &str, error: &ServiceError) {
    emit(
        app,
        AppNotice {
            error: serde_json::to_value(error).ok(),
            ..blank(code)
        },
    );
}

/// Raises the notice a settings load produced.
pub fn raise_storage(app: &AppHandle, notice: &StorageNotice) {
    emit(
        app,
        AppNotice {
            backup_path: notice.backup_path.clone(),
            reason: Some(notice.reason.clone()),
            ..blank(notice.code)
        },
    );
}

fn emit(app: &AppHandle, notice: AppNotice) {
    let notice = app.state::<Notices>().push(notice);
    let _ = app.emit(NOTICE_EVENT, &notice);
}

/// Every notice since launch (at most 32), oldest first.
#[tauri::command]
pub fn app_notices(notices: NoticeState<'_>) -> Vec<AppNotice> {
    notices.all()
}
