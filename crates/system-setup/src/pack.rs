//! Pure decisions about the VB-Cable driver pack, its installer and the restart that follows.

use std::path::{Path, PathBuf};

use serde::Serialize;

/// Official download page; opened in the user's browser, never fetched by the app.
pub const DOWNLOAD_PAGE_URL: &str = "https://vb-audio.com/Cable/";
/// The 64-bit installer inside the driver pack.
pub const SETUP_EXE_NAME: &str = "VBCABLE_Setup_x64.exe";
/// Lower-case start of the pack's file name (`VBCABLE_Driver_Pack45.zip`, `..._Pack43 (1).zip`).
const PACK_NAME_PREFIX: &str = "vbcable_driver_pack";
const ZIP_EXTENSION: &str = ".zip";
/// Lower-case start of the installer's entry under `...\CurrentVersion\Uninstall`.
const UNINSTALL_KEY_PREFIX: &str = "vb:vbcable";
/// VB-Audio signs as Vincent Burel's sole proprietorship, with an EV code signing certificate.
/// These subject fields were read from the installer of a real VB-Cable install (certificate
/// SHA-1 `A77952D93229D0EC36E2543081EEA7D125732B9C`, issued by "GlobalSign GCC R45 EV
/// CodeSigning CA 2020"). The thumbprint is deliberately not pinned: that certificate expired
/// in 2025 (the signature stays valid through its timestamp) and a renewal changes it. The
/// legal name and business registration number identify the publisher across renewals, and an
/// EV issuer only certifies them after validating the registered business. A different
/// publisher name or certificate authority fails closed and needs an update here.
const SIGNER_NAME: &str = "BUREL VINCENT Entrepreneur individuel";
const SIGNER_COUNTRY: &str = "FR";
/// French business registration number (the subject's `serialNumber` attribute).
const SIGNER_REGISTRATION: &str = "423 734 177";
const ISSUER_ORGANIZATION: &str = "GlobalSign nv-sa";
const ISSUER_COUNTRY: &str = "BE";
/// Packs are a few megabytes; anything empty or this large is not one.
pub const MAX_PACK_BYTES: u64 = 64 * 1024 * 1024;
/// Most the installer's files may take once unpacked or copied (the real pack is a few
/// megabytes).
pub const MAX_UNPACKED_BYTES: u64 = 128 * 1024 * 1024;
/// Most entries (files and folders) a pack may unpack to.
pub const MAX_ARCHIVE_ENTRIES: usize = 512;
/// Most files copied to run the installer (the real pack holds a few dozen at most).
pub const MAX_STAGED_FILES: usize = 64;
/// Lower-case start of the executables that belong to the pack.
const PACK_EXE_PREFIX: &str = "vbcable";
const EXE_EXTENSION: &str = ".exe";
/// Lower-case endings of the data files the installer reads from its own folder. DLLs,
/// manifests and `.local` files are left out on purpose: Windows would load them into the
/// elevated process.
const PAYLOAD_DATA_EXTENSIONS: [&str; 5] = [".sys", ".inf", ".cat", ".ico", ".txt"];
/// Two boot-time estimates closer than this belong to the same Windows session. The estimate
/// (now minus uptime) drifts by seconds, a restart moves it by minutes at least.
const SAME_BOOT_TOLERANCE_SECS: u64 = 90;
/// Lower-case hardware ID of VB-Cable's root-enumerated device node.
const CABLE_HARDWARE_ID_PREFIX: &str = "vbaudiovacwdm";
/// `ERROR_SUCCESS_REBOOT_REQUIRED` and `ERROR_SUCCESS_REBOOT_INITIATED`.
const RESTART_EXIT_CODES: [u32; 2] = [3010, 1641];
/// `CM_PROB_NEED_RESTART`.
const CM_PROB_NEED_RESTART: u32 = 14;

/// A file that looks like a downloaded driver pack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PackCandidate {
    pub path: PathBuf,
    /// Last modification, seconds since the Unix epoch.
    pub modified_unix: u64,
    pub size: u64,
}

fn lower_file_name(path: &Path) -> Option<String> {
    path.file_name()
        .map(|name| name.to_string_lossy().to_lowercase())
}

/// Whether a file name is a VB-Cable driver pack (any version, browser-renamed copies included).
pub fn is_driver_pack_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.starts_with(PACK_NAME_PREFIX) && lower.ends_with(ZIP_EXTENSION)
}

/// Whether a file beside the installer is copied along with it. Every executable among
/// these must carry VB-Audio's signature; Windows itself enforces the signature of the
/// driver files when it installs them.
pub fn is_installer_payload(name: &str) -> bool {
    let lower = name.to_lowercase();
    if lower.ends_with(EXE_EXTENSION) {
        lower.starts_with(PACK_EXE_PREFIX)
    } else {
        PAYLOAD_DATA_EXTENSIONS
            .iter()
            .any(|extension| lower.ends_with(extension))
    }
}

/// The most recently downloaded pack of a plausible size.
pub fn newest_pack(candidates: Vec<PackCandidate>) -> Option<PackCandidate> {
    candidates
        .into_iter()
        .filter(|candidate| candidate.size > 0 && candidate.size <= MAX_PACK_BYTES)
        .filter(|candidate| {
            lower_file_name(&candidate.path).is_some_and(|name| is_driver_pack_name(&name))
        })
        .max_by_key(|candidate| candidate.modified_unix)
}

/// Whether a key under `...\CurrentVersion\Uninstall` is VB-Cable's (`VB:VBCABLE {...}`).
pub fn is_cable_uninstall_key(name: &str) -> bool {
    name.to_lowercase().starts_with(UNINSTALL_KEY_PREFIX)
}

/// The attributes of a signing certificate that identify its publisher and issuer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SignerIdentity {
    pub common_name: String,
    pub organization: String,
    pub country: String,
    pub serial_number: String,
    pub issuer_organization: String,
    pub issuer_country: String,
}

/// Whether a signing certificate is VB-Audio's: every field must match exactly. The caller
/// must already have verified the signature and its chain.
pub fn is_trusted_signer(signer: &SignerIdentity) -> bool {
    signer.common_name == SIGNER_NAME
        && signer.organization == SIGNER_NAME
        && signer.country == SIGNER_COUNTRY
        && signer.serial_number == SIGNER_REGISTRATION
        && signer.issuer_organization == ISSUER_ORGANIZATION
        && signer.issuer_country == ISSUER_COUNTRY
}

/// Whether Windows has restarted between two boot-time estimates.
pub fn rebooted_since(recorded_boot_unix: u64, current_boot_unix: u64) -> bool {
    current_boot_unix.abs_diff(recorded_boot_unix) > SAME_BOOT_TOLERANCE_SECS
}

/// Whether one entry of a device's hardware IDs is the VB-Cable driver (`VBAudioVACWDM`).
pub fn is_cable_hardware_id(id: &str) -> bool {
    id.to_lowercase().starts_with(CABLE_HARDWARE_ID_PREFIX)
}

/// Whether an installer's exit code asks for a restart (the Windows Installer convention:
/// `ERROR_SUCCESS_REBOOT_REQUIRED`, `ERROR_SUCCESS_REBOOT_INITIATED`).
pub fn exit_code_requests_restart(exit_code: u32) -> bool {
    RESTART_EXIT_CODES.contains(&exit_code)
}

/// Status of the VB-Cable device node, as Plug and Play reports it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DevNodeStatus {
    /// `DN_NEED_RESTART`: the device only starts after a restart.
    pub need_restart_flag: bool,
    /// The problem code, when `DN_HAS_PROBLEM` is set.
    pub problem: Option<u32>,
}

/// Whether a device node waits for Windows to restart.
pub fn devnode_needs_restart(status: DevNodeStatus) -> bool {
    status.need_restart_flag || status.problem == Some(CM_PROB_NEED_RESTART)
}

/// What the user pointed at: the zip, an already extracted folder, or the installer itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackSource {
    Zip(PathBuf),
    Folder(PathBuf),
    Setup(PathBuf),
}

/// Classifies a picked path; `None` when it is none of the three.
pub fn classify_source(path: &Path, is_dir: bool) -> Option<PackSource> {
    if is_dir {
        return Some(PackSource::Folder(path.to_path_buf()));
    }
    let name = lower_file_name(path)?;
    if name == SETUP_EXE_NAME.to_lowercase() {
        Some(PackSource::Setup(path.to_path_buf()))
    } else if name.ends_with(ZIP_EXTENSION) {
        Some(PackSource::Zip(path.to_path_buf()))
    } else {
        None
    }
}

/// The installer among the files of an extracted pack: the shallowest match wins.
pub fn find_setup_in(files: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    let wanted = SETUP_EXE_NAME.to_lowercase();
    files
        .into_iter()
        .filter(|path| lower_file_name(path).as_deref() == Some(wanted.as_str()))
        .min_by_key(|path| path.components().count())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(name: &str, modified_unix: u64, size: u64) -> PackCandidate {
        PackCandidate {
            path: PathBuf::from(format!(r"C:\Users\me\Downloads\{name}")),
            modified_unix,
            size,
        }
    }

    #[test]
    fn the_cable_device_and_restart_signals_are_recognised() {
        assert!(is_cable_hardware_id("VBAudioVACWDM"));
        assert!(is_cable_hardware_id("vbaudiovacwdm"));
        assert!(!is_cable_hardware_id("VBAudioVMVAIOMME"));
        assert!(!is_cable_hardware_id("MMDEVAPI\\AudioEndpoints"));
        assert!(exit_code_requests_restart(3010));
        assert!(exit_code_requests_restart(1641));
        assert!(!exit_code_requests_restart(0));
        assert!(!exit_code_requests_restart(1));
        assert!(!devnode_needs_restart(DevNodeStatus::default()));
        assert!(devnode_needs_restart(DevNodeStatus {
            need_restart_flag: true,
            problem: None
        }));
        assert!(devnode_needs_restart(DevNodeStatus {
            need_restart_flag: false,
            problem: Some(14)
        }));
        assert!(!devnode_needs_restart(DevNodeStatus {
            need_restart_flag: false,
            problem: Some(28)
        }));
    }

    #[test]
    fn pack_names_match_any_version_and_browser_copies() {
        assert!(is_driver_pack_name("VBCABLE_Driver_Pack45.zip"));
        assert!(is_driver_pack_name("VBCABLE_Driver_Pack43 (1).zip"));
        assert!(is_driver_pack_name("vbcable_driver_pack.ZIP"));
        assert!(!is_driver_pack_name("VBCABLE_Driver_Pack45.zip.crdownload"));
        assert!(!is_driver_pack_name("VoicemeeterSetup.zip"));
        assert!(!is_driver_pack_name("my VBCABLE_Driver_Pack45.zip"));
    }

    #[test]
    fn only_driver_files_and_pack_executables_travel_with_the_installer() {
        for name in [
            "VBCABLE_Setup_x64.exe",
            "VBCABLE_ControlPanel.exe",
            "vbaudio_cable64_win10.sys",
            "vbMmeCable64_win10.INF",
            "vbaudio_cable64_win10.cat",
            "pin_in.ico",
            "readme.txt",
        ] {
            assert!(is_installer_payload(name), "{name}");
        }
        for name in [
            "version.dll",
            "VBCABLE_Setup_x64.exe.manifest",
            "VBCABLE_Setup_x64.exe.local",
            "other_setup.exe",
            "script.bat",
        ] {
            assert!(!is_installer_payload(name), "{name}");
        }
    }

    #[test]
    fn the_newest_plausible_pack_wins() {
        let picked = newest_pack(vec![
            candidate("VBCABLE_Driver_Pack43.zip", 100, 1_000_000),
            candidate("VBCABLE_Driver_Pack45.zip", 300, 1_000_000),
            candidate("VBCABLE_Driver_Pack46.zip", 400, 0),
            candidate("VBCABLE_Driver_Pack47.zip", 500, MAX_PACK_BYTES + 1),
            candidate("other.zip", 900, 1_000_000),
        ])
        .unwrap();
        assert!(picked.path.ends_with("VBCABLE_Driver_Pack45.zip"));
        assert_eq!(newest_pack(Vec::new()), None);
    }

    #[test]
    fn the_uninstall_key_is_recognised() {
        assert!(is_cable_uninstall_key("VB:VBCABLE {87459874-1236-4469}"));
        assert!(!is_cable_uninstall_key(
            "VB:VoiceMeeter {17359A74-1236-5467}"
        ));
    }

    fn vb_audio_signer() -> SignerIdentity {
        SignerIdentity {
            common_name: "BUREL VINCENT Entrepreneur individuel".into(),
            organization: "BUREL VINCENT Entrepreneur individuel".into(),
            country: "FR".into(),
            serial_number: "423 734 177".into(),
            issuer_organization: "GlobalSign nv-sa".into(),
            issuer_country: "BE".into(),
        }
    }

    #[test]
    fn only_the_exact_signer_identity_is_trusted() {
        assert!(is_trusted_signer(&vb_audio_signer()));
        assert!(!is_trusted_signer(&SignerIdentity::default()));
        // Names that merely contain the publisher's belong to other publishers.
        let impostors: [fn(&mut SignerIdentity); 7] = [
            |s| s.common_name.push_str(" Ltd"),
            |s| s.common_name = "VB-Audio Software".into(),
            |s| s.organization.insert_str(0, "Not "),
            |s| s.country = "US".into(),
            |s| s.serial_number = "423 734 178".into(),
            |s| s.issuer_organization = "Some Other CA".into(),
            |s| s.issuer_country = "US".into(),
        ];
        for change in impostors {
            let mut signer = vb_audio_signer();
            change(&mut signer);
            assert!(!is_trusted_signer(&signer), "{signer:?}");
        }
    }

    #[test]
    fn a_restart_moves_the_boot_time_beyond_the_drift() {
        assert!(!rebooted_since(1_000_000, 1_000_000));
        assert!(!rebooted_since(1_000_000, 1_000_030));
        assert!(!rebooted_since(1_000_030, 1_000_000));
        assert!(rebooted_since(1_000_000, 1_003_600));
    }

    #[test]
    fn picked_paths_are_classified() {
        let dir = Path::new(r"C:\Downloads\VBCABLE_Driver_Pack45");
        assert_eq!(
            classify_source(dir, true),
            Some(PackSource::Folder(dir.into()))
        );
        let setup = Path::new(r"C:\x\vbcable_setup_x64.EXE");
        assert_eq!(
            classify_source(setup, false),
            Some(PackSource::Setup(setup.into()))
        );
        let zip = Path::new(r"C:\x\pack.zip");
        assert_eq!(
            classify_source(zip, false),
            Some(PackSource::Zip(zip.into()))
        );
        assert_eq!(classify_source(Path::new(r"C:\x\notes.txt"), false), None);
        assert_eq!(
            classify_source(Path::new(r"C:\x\VBCABLE_Setup.exe"), false),
            None
        );
    }

    #[test]
    fn the_shallowest_installer_is_found() {
        let found = find_setup_in([
            PathBuf::from(r"T:\x\readme.txt"),
            PathBuf::from(r"T:\x\nested\deeper\VBCABLE_Setup_x64.exe"),
            PathBuf::from(r"T:\x\VBCABLE_Setup_x64.exe"),
            PathBuf::from(r"T:\x\VBCABLE_Setup.exe"),
        ]);
        assert_eq!(found, Some(PathBuf::from(r"T:\x\VBCABLE_Setup_x64.exe")));
        assert_eq!(
            find_setup_in([PathBuf::from(r"T:\x\VBCABLE_Setup.exe")]),
            None
        );
    }
}
