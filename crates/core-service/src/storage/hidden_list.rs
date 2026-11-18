//! The list of deleted built-ins kept next to the overrides of a factory store (`hidden.json`),
//! shared by the character and the preset overrides.
//!
//! A damaged list reads as empty, so it can never lose the built-ins.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use super::atomic_file::{read_limited, write_atomic};
use crate::error::ServiceError;

/// Name of the file that lists the deleted built-ins.
pub(super) const HIDDEN_FILE_NAME: &str = "hidden.json";
/// Largest hidden list that is read, in bytes.
const MAX_HIDDEN_FILE_BYTES: u64 = 64 * 1024;

/// The ids in `dir`'s hidden list that satisfy `is_known`.
pub(super) fn read(dir: &Path, is_known: impl Fn(&str) -> bool) -> BTreeSet<String> {
    let Ok(bytes) = read_limited(&dir.join(HIDDEN_FILE_NAME), MAX_HIDDEN_FILE_BYTES) else {
        return BTreeSet::new();
    };
    let Ok(Value::Object(document)) = serde_json::from_slice::<Value>(&bytes) else {
        return BTreeSet::new();
    };
    document
        .get("hidden")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|id| is_known(id))
        .map(str::to_owned)
        .collect()
}

/// Replaces `dir`'s hidden list.
pub(super) fn write(
    dir: &Path,
    hidden: &BTreeSet<String>,
    action: &'static str,
) -> Result<(), ServiceError> {
    let bytes = serde_json::to_vec_pretty(&json!({ "hidden": hidden })).unwrap_or_default();
    write_atomic(&dir.join(HIDDEN_FILE_NAME), &bytes)
        .map_err(|error| ServiceError::io(action, &error))
}

/// Deletes `path`, which is fine when it is already gone.
pub(super) fn remove_if_present(path: &Path, action: &'static str) -> Result<(), ServiceError> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(ServiceError::io(action, &error))
        }
        _ => Ok(()),
    }
}
