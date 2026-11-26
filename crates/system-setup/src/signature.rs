//! Authenticode verification of the installer: `WinVerifyTrust` checks that the file is intact
//! and chains to a trusted root, then the signer's certificate is read from the same
//! verification state and compared with VB-Audio's identity ([`pack::is_trusted_signer`]).

use std::fs::File;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;

use windows::Win32::Foundation::{
    CRYPT_E_NO_REVOCATION_CHECK, CRYPT_E_REVOCATION_OFFLINE, HANDLE, HWND,
};
use windows::Win32::Security::Cryptography::{
    CERT_CONTEXT, CERT_NAME_ATTR_TYPE, CERT_NAME_ISSUER_FLAG, CertGetNameStringW,
    szOID_COMMON_NAME, szOID_COUNTRY_NAME, szOID_DEVICE_SERIAL_NUMBER, szOID_ORGANIZATION_NAME,
};
use windows::Win32::Security::WinTrust::{
    WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0,
    WINTRUST_DATA_REVOCATION_CHECKS, WINTRUST_FILE_INFO, WTD_CHOICE_FILE,
    WTD_REVOCATION_CHECK_CHAIN_EXCLUDE_ROOT, WTD_REVOKE_NONE, WTD_REVOKE_WHOLECHAIN,
    WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE, WTHelperGetProvCertFromChain,
    WTHelperGetProvSignerFromChain, WTHelperProvDataFromStateData, WinVerifyTrust,
};
use windows::core::{PCSTR, PCWSTR};

use crate::SetupError;
use crate::pack::{self, SignerIdentity};

/// Longest certificate name attribute read, plus the terminator.
const MAX_ATTRIBUTE: usize = 256;

fn untrusted(reason: impl Into<String>) -> SetupError {
    SetupError::UntrustedInstaller(reason.into())
}

/// One attribute of a certificate's subject, or of its issuer with [`CERT_NAME_ISSUER_FLAG`].
///
/// # Safety
/// `cert` must point to a live certificate context.
unsafe fn attribute(cert: *const CERT_CONTEXT, flags: u32, oid: PCSTR) -> String {
    let mut buffer = [0u16; MAX_ATTRIBUTE];
    // SAFETY: `cert` is live per the contract; `oid` is a NUL-terminated constant.
    let len = unsafe {
        CertGetNameStringW(
            cert,
            CERT_NAME_ATTR_TYPE,
            flags,
            Some(oid.0.cast()),
            Some(&mut buffer),
        )
    };
    // The count includes the terminator; 1 means the attribute is absent.
    String::from_utf16_lossy(&buffer[..(len as usize).saturating_sub(1)])
}

/// The leaf certificate of the first signature in a successful verification state.
///
/// # Safety
/// `state` must be the state handle of a verification that has not been closed.
unsafe fn signer_identity(state: HANDLE) -> Option<SignerIdentity> {
    // SAFETY: the pointers returned by the helpers live as long as `state`; each is checked
    // for null before use.
    unsafe {
        let data = WTHelperProvDataFromStateData(state);
        if data.is_null() {
            return None;
        }
        let signer = WTHelperGetProvSignerFromChain(data, 0, false, 0);
        if signer.is_null() {
            return None;
        }
        let leaf = WTHelperGetProvCertFromChain(signer, 0);
        if leaf.is_null() || (*leaf).pCert.is_null() {
            return None;
        }
        let cert = (*leaf).pCert;
        let subject = |oid| attribute(cert, 0, oid);
        let issuer = |oid| attribute(cert, CERT_NAME_ISSUER_FLAG, oid);
        Some(SignerIdentity {
            common_name: subject(szOID_COMMON_NAME),
            organization: subject(szOID_ORGANIZATION_NAME),
            country: subject(szOID_COUNTRY_NAME),
            serial_number: subject(szOID_DEVICE_SERIAL_NUMBER),
            issuer_organization: issuer(szOID_ORGANIZATION_NAME),
            issuer_country: issuer(szOID_COUNTRY_NAME),
        })
    }
}

/// One `WinVerifyTrust` pass over the open file. On failure returns the trust status code; on
/// success, the signer (if it could be read from the verification state).
fn win_verify_trust(
    path: &[u16],
    file: &File,
    revocation: WINTRUST_DATA_REVOCATION_CHECKS,
) -> Result<Option<SignerIdentity>, i32> {
    let mut file_info = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(path.as_ptr()),
        hFile: HANDLE(file.as_raw_handle()),
        pgKnownSubject: std::ptr::null_mut(),
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: revocation,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 {
            pFile: &mut file_info,
        },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_REVOCATION_CHECK_CHAIN_EXCLUDE_ROOT,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // No window: the check never shows UI.
    let window = HWND(-1isize as *mut _);
    // SAFETY: `data`, `file_info`, `path` and the file handle outlive both calls; the state
    // opened by the first call is read before the second one closes it.
    unsafe {
        let status = WinVerifyTrust(window, &mut action, (&raw mut data).cast());
        let signer = (status == 0)
            .then(|| signer_identity(data.hWVTStateData))
            .flatten();
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(window, &mut action, (&raw mut data).cast());
        if status == 0 { Ok(signer) } else { Err(status) }
    }
}

/// Requires an intact, trusted Authenticode signature made by VB-Audio. `file` is the open
/// handle of `path`, so the bytes checked are the ones the caller holds.
pub fn verify(path: &Path, file: &File) -> Result<(), SetupError> {
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut result = win_verify_trust(&wide, file, WTD_REVOKE_WHOLECHAIN);
    // Revocation servers may be unreachable (a first install can be offline). Only that case
    // falls back to a check without revocation; a revoked certificate is still rejected.
    if let Err(status) = result
        && (status == CRYPT_E_REVOCATION_OFFLINE.0 || status == CRYPT_E_NO_REVOCATION_CHECK.0)
    {
        result = win_verify_trust(&wide, file, WTD_REVOKE_NONE);
    }
    let signer = result
        .map_err(|status| untrusted(format!("invalid signature (0x{status:08X})")))?
        .ok_or_else(|| untrusted("the signer could not be read"))?;
    if pack::is_trusted_signer(&signer) {
        Ok(())
    } else {
        Err(untrusted(format!(
            "unexpected signer: {}",
            signer.common_name
        )))
    }
}
