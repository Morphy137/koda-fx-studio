//! Error type shared by every module of the probe.

use std::fmt;

/// Human-readable error carrying the full context chain as one message.
#[derive(Debug, Clone)]
pub struct ProbeError {
    message: String,
}

impl ProbeError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for ProbeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for ProbeError {}

impl From<windows::core::Error> for ProbeError {
    fn from(error: windows::core::Error) -> Self {
        // The cast reinterprets the signed HRESULT bits as the conventional unsigned hex code.
        let code = error.code().0 as u32;
        Self::new(format!("{} (HRESULT 0x{code:08X})", error.message().trim()))
    }
}

impl From<std::io::Error> for ProbeError {
    fn from(error: std::io::Error) -> Self {
        Self::new(error.to_string())
    }
}

pub type Result<T> = std::result::Result<T, ProbeError>;

/// Prefixes an error with a description of the operation that failed.
pub trait Context<T> {
    fn context(self, operation: &str) -> Result<T>;
}

impl<T, E: Into<ProbeError>> Context<T> for std::result::Result<T, E> {
    fn context(self, operation: &str) -> Result<T> {
        self.map_err(|error| ProbeError::new(format!("{operation}: {}", error.into())))
    }
}
