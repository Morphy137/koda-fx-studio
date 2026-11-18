//! Error type shared by every module of the probe.

use std::fmt;

/// Human-readable error carrying the full context chain as one message.
#[derive(Debug, Clone, PartialEq, Eq)]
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
        Self::new(format!(
            "{} (HRESULT {})",
            error.message().trim(),
            hresult_hex(error.code().0)
        ))
    }
}

impl From<std::io::Error> for ProbeError {
    fn from(error: std::io::Error) -> Self {
        Self::new(error.to_string())
    }
}

pub type Result<T> = std::result::Result<T, ProbeError>;

/// Formats an HRESULT the way Windows documentation prints it (`0x88890008`).
pub fn hresult_hex(code: i32) -> String {
    // The cast reinterprets the signed HRESULT bits as the conventional unsigned hex code.
    format!("0x{:08X}", code as u32)
}

/// Prefixes an error with a description of the operation that failed.
pub trait Context<T> {
    fn context(self, operation: &str) -> Result<T>;
}

impl<T, E: Into<ProbeError>> Context<T> for std::result::Result<T, E> {
    fn context(self, operation: &str) -> Result<T> {
        self.map_err(|error| ProbeError::new(format!("{operation}: {}", error.into())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hresult_is_printed_as_unsigned_hex() {
        assert_eq!(hresult_hex(0x8889_0008_u32 as i32), "0x88890008");
        assert_eq!(hresult_hex(0), "0x00000000");
    }

    #[test]
    fn context_prefixes_the_operation() {
        let failing: std::result::Result<(), ProbeError> = Err(ProbeError::new("boom"));
        let error = failing.context("Initialize").unwrap_err();
        assert_eq!(error.to_string(), "Initialize: boom");
    }
}
