//! First-run experience: the components check (VB-Cable, a microphone, an output for
//! monitoring), the quick setup and the tour, with progress that survives closing the app and
//! restarting Windows.
//!
//! The progress lives in the preferences object under a backend-owned key, like the app
//! profiles, so a save from the frontend never overwrites it. Assessing the devices and every
//! transition are pure functions; [`probe_components`] is the only place that asks the system.
//!
//! VB-Cable phases:
//! - `present`: both endpoints are active.
//! - `missing`: neither the endpoints nor the driver are there (also after an interrupted or
//!   cancelled install, recorded in `last_attempt`).
//! - `setup_running`: the installer was launched; only seen if the app closed meanwhile, and
//!   resolved by the next check.
//! - `reboot_pending`: Windows must restart before the driver works: its endpoints are not
//!   active yet, its device node says so, the installer's exit code asked for it, or the driver
//!   was installed fresh in this session (VB-Audio's installer asks for a restart then, and
//!   until it happens the endpoints may be listed but not work). The boot time is recorded so
//!   the next check can tell whether Windows has restarted since; while it has not, the phase
//!   stays even if the endpoints are listed, unless the user chooses to continue anyway.
//! - `skipped`: the user does not want a virtual microphone; never offered again unless the
//!   setup is run again or the endpoints show up by themselves.

use fs_audio_engine::{DeviceFlow, DeviceInfo, DeviceKind, MicProfile, is_virtual_cable_capture};
pub use fs_system_setup::{self as system, ElevatedOutcome, PackCandidate};
use fs_system_setup::{exit_code_requests_restart, rebooted_since};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{AudioService, ServiceError};

/// Key of the progress inside the preferences object.
pub(crate) const FIRST_RUN_KEY: &str = "first_run";
/// Case-insensitive marker of VB-Audio endpoints that are never a monitoring output.
const VB_AUDIO_MARKER: &str = "vb-audio";
/// Plausible range of a measured room noise floor, in dBFS.
const NOISE_FLOOR_RANGE_DB: (f32, f32) = (-140.0, 0.0);

/// Where the first-run flow stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FirstRunStage {
    #[default]
    Components,
    QuickSetup,
    Tour,
    Done,
}

/// Step of the quick setup to resume at.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuickSetupStep {
    #[default]
    Mic,
    Noise,
    Preset,
    /// Telling Discord, OBS, games... to use the cable. Stored as `discord` before 9.1b.
    #[serde(alias = "discord")]
    Apps,
}

/// See the module documentation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CablePhase {
    #[default]
    Unknown,
    Present,
    Missing,
    SetupRunning,
    RebootPending,
    Skipped,
}

/// How the last install attempt that did not install anything ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttemptOutcome {
    /// The UAC prompt was declined.
    Declined,
    /// The installer ran and closed without installing (cancelled in VB-Audio's dialog).
    NotInstalled,
    /// The app closed while the installer was running and nothing was installed.
    Interrupted,
}

/// The persisted progress.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FirstRunState {
    pub stage: FirstRunStage,
    pub quick_step: QuickSetupStep,
    /// The flow was finished or skipped at least once; a later run is optional.
    pub completed: bool,
    pub tour_done: bool,
    pub cable: CablePhase,
    /// Boot time (seconds since the Unix epoch) when the restart became pending.
    pub reboot_boot_unix: Option<u64>,
    /// The "VB-Cable skipped" reminder was dismissed.
    pub reminder_dismissed: bool,
    pub last_attempt: Option<AttemptOutcome>,
    /// Room noise floor measured in the quick setup, in dBFS.
    pub noise_floor_db: Option<f32>,
}

impl FirstRunState {
    fn from_value_lenient(value: Option<&Value>) -> Self {
        value
            .cloned()
            .and_then(|value| serde_json::from_value::<Self>(value).ok())
            .map(Self::sanitized)
            .unwrap_or_default()
    }

    fn sanitized(mut self) -> Self {
        self.noise_floor_db = self.noise_floor_db.filter(|db| {
            db.is_finite() && (NOISE_FLOOR_RANGE_DB.0..=NOISE_FLOOR_RANGE_DB.1).contains(db)
        });
        if self.cable != CablePhase::RebootPending {
            self.reboot_boot_unix = None;
        }
        self
    }
}

/// Changes the frontend may make; absent fields are kept.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct FirstRunPatch {
    pub stage: Option<FirstRunStage>,
    pub quick_step: Option<QuickSetupStep>,
    pub completed: Option<bool>,
    pub tour_done: Option<bool>,
    pub reminder_dismissed: Option<bool>,
    pub noise_floor_db: Option<f32>,
    /// `true`: the user does not want VB-Cable; `false`: offer it again.
    pub cable_skipped: Option<bool>,
    /// `true`: the endpoints are listed and the user goes on without the pending restart.
    pub continue_without_restart: Option<bool>,
}

/// Whether VB-Cable can be used right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CableAvailability {
    Ready,
    /// The driver is installed but its endpoints are not active (usually until a restart).
    NeedsReboot,
    Missing,
}

/// What the system offers for the first run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ComponentReport {
    pub cable: CableAvailability,
    /// The render side, `CABLE Input`, the app plays into.
    pub cable_input: bool,
    /// The capture side, `CABLE Output`, other apps record from.
    pub cable_output: bool,
    pub driver_installed: bool,
    /// Active microphones (virtual cable outputs excluded).
    pub microphones: usize,
    /// A Fifine K688 is among them (recognised by USB VID/PID).
    pub k688: bool,
    /// Active outputs that can carry monitoring (virtual cables excluded).
    pub outputs: usize,
}

impl ComponentReport {
    /// Everything the app needs is there.
    pub fn all_ready(&self) -> bool {
        self.cable == CableAvailability::Ready && self.microphones > 0 && self.outputs > 0
    }
}

/// The progress with the facts of this check, for the wizard.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FirstRunStatus {
    pub state: FirstRunState,
    pub components: ComponentReport,
    /// A restart was pending, Windows has restarted since and the endpoints are still missing.
    pub reboot_did_not_help: bool,
}

/// What an install attempt achieved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallResult {
    Installed,
    RebootNeeded,
    Declined,
    NotInstalled,
}

fn is_vb_audio_render(device: &DeviceInfo) -> bool {
    device.kind == DeviceKind::VirtualCable || device.name.to_lowercase().contains(VB_AUDIO_MARKER)
}

/// What Plug and Play and the uninstall entries say about the driver.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DriverProbe {
    /// Its uninstall entry exists.
    pub installed: bool,
    /// Its device node waits for a restart.
    pub needs_restart: bool,
}

/// Assesses the active endpoints. The driver probe tells a pending restart from a missing
/// driver when the endpoints are absent, and catches a device node waiting for a restart while
/// its endpoints are already listed.
pub fn assess(devices: &[DeviceInfo], driver: DriverProbe) -> ComponentReport {
    let of = |flow: DeviceFlow| devices.iter().filter(move |device| device.flow == flow);
    let cable_input = of(DeviceFlow::Render).any(|device| device.kind == DeviceKind::VirtualCable);
    let cable_output = of(DeviceFlow::Capture).any(is_virtual_cable_capture);
    let microphones: Vec<&DeviceInfo> = of(DeviceFlow::Capture)
        .filter(|device| device.kind == DeviceKind::Microphone)
        .collect();
    let driver_installed = driver.installed;
    let cable = if driver.needs_restart {
        CableAvailability::NeedsReboot
    } else if cable_input && cable_output {
        CableAvailability::Ready
    } else if driver_installed {
        CableAvailability::NeedsReboot
    } else {
        CableAvailability::Missing
    };
    ComponentReport {
        cable,
        cable_input,
        cable_output,
        driver_installed,
        microphones: microphones.len(),
        k688: microphones
            .iter()
            .any(|device| device.profile == Some(MicProfile::FifineK688)),
        outputs: of(DeviceFlow::Render)
            .filter(|device| !is_vb_audio_render(device))
            .count(),
    }
}

/// Brings the cable phase in line with what the system reports. Returns true when the state
/// changed.
pub fn reconcile(state: &mut FirstRunState, report: &ComponentReport, boot_unix: u64) -> bool {
    let before = state.clone();
    match report.cable {
        CableAvailability::Ready => {
            if !restart_pending_this_boot(state, boot_unix) {
                state.cable = CablePhase::Present;
                state.reboot_boot_unix = None;
                state.last_attempt = None;
            }
        }
        CableAvailability::NeedsReboot => {
            if state.cable != CablePhase::Skipped && state.cable != CablePhase::RebootPending {
                state.cable = CablePhase::RebootPending;
                state.reboot_boot_unix = Some(boot_unix);
                state.last_attempt = None;
            }
        }
        CableAvailability::Missing => {
            if state.cable == CablePhase::SetupRunning {
                state.last_attempt = Some(AttemptOutcome::Interrupted);
            }
            if state.cable != CablePhase::Skipped {
                state.cable = CablePhase::Missing;
            }
            state.reboot_boot_unix = None;
        }
    }
    *state != before
}

/// A restart was recorded as pending and Windows has not restarted since.
fn restart_pending_this_boot(state: &FirstRunState, boot_unix: u64) -> bool {
    state.cable == CablePhase::RebootPending
        && state
            .reboot_boot_unix
            .is_some_and(|recorded| !rebooted_since(recorded, boot_unix))
}

/// Whether a pending restart has happened without the endpoints showing up.
pub fn reboot_did_not_help(state: &FirstRunState, boot_unix: u64) -> bool {
    state.cable == CablePhase::RebootPending
        && state
            .reboot_boot_unix
            .is_some_and(|recorded| rebooted_since(recorded, boot_unix))
}

/// Records how an install attempt ended, given the cable before the installer ran and the
/// devices found afterwards.
pub fn record_install(
    state: &mut FirstRunState,
    outcome: ElevatedOutcome,
    cable_before: CableAvailability,
    report: &ComponentReport,
    boot_unix: u64,
) -> InstallResult {
    if outcome == ElevatedOutcome::Declined && report.cable == CableAvailability::Missing {
        state.cable = CablePhase::Missing;
        state.last_attempt = Some(AttemptOutcome::Declined);
        return InstallResult::Declined;
    }
    if let ElevatedOutcome::Finished { exit_code } = outcome {
        let fresh_install =
            cable_before != CableAvailability::Ready && report.cable == CableAvailability::Ready;
        if exit_code_requests_restart(exit_code) || fresh_install {
            state.cable = CablePhase::RebootPending;
            state.reboot_boot_unix = Some(boot_unix);
            state.last_attempt = None;
            return InstallResult::RebootNeeded;
        }
    }
    // The installer ran: whatever it left behind is now the truth.
    if state.cable == CablePhase::SetupRunning {
        state.cable = CablePhase::Missing;
    }
    reconcile(state, report, boot_unix);
    match report.cable {
        CableAvailability::Ready => InstallResult::Installed,
        CableAvailability::NeedsReboot => InstallResult::RebootNeeded,
        CableAvailability::Missing => {
            state.last_attempt = Some(AttemptOutcome::NotInstalled);
            InstallResult::NotInstalled
        }
    }
}

/// Applies a frontend patch.
pub fn apply_patch(state: &mut FirstRunState, patch: FirstRunPatch) {
    if let Some(stage) = patch.stage {
        state.stage = stage;
    }
    if let Some(step) = patch.quick_step {
        state.quick_step = step;
    }
    if let Some(completed) = patch.completed {
        state.completed = completed;
    }
    if let Some(done) = patch.tour_done {
        state.tour_done = done;
    }
    if let Some(dismissed) = patch.reminder_dismissed {
        state.reminder_dismissed = dismissed;
    }
    if let Some(db) = patch.noise_floor_db {
        state.noise_floor_db = Some(db);
    }
    match patch.cable_skipped {
        Some(true) if state.cable != CablePhase::Present => {
            state.cable = CablePhase::Skipped;
            state.reboot_boot_unix = None;
            state.reminder_dismissed = false;
        }
        Some(false) if state.cable == CablePhase::Skipped => state.cable = CablePhase::Unknown,
        _ => {}
    }
    if patch.continue_without_restart == Some(true) && state.cable == CablePhase::RebootPending {
        state.cable = CablePhase::Present;
    }
    *state = std::mem::take(state).sanitized();
}

/// Starts the setup again from the components check; a skipped VB-Cable is offered again and
/// the tour is left as it was.
pub fn restart_setup(state: &mut FirstRunState) {
    state.stage = FirstRunStage::Components;
    state.quick_step = QuickSetupStep::Mic;
    state.reminder_dismissed = false;
    state.last_attempt = None;
    if state.cable == CablePhase::Skipped {
        state.cable = CablePhase::Unknown;
    }
}

/// Lists the active endpoints and probes the driver. Takes no lock; may take a few tens of
/// milliseconds, so it never runs on the UI thread.
pub fn probe_components() -> Result<ComponentReport, ServiceError> {
    let devices = fs_audio_engine::list_devices()?;
    let driver = DriverProbe {
        installed: fs_system_setup::driver_installed(),
        needs_restart: fs_system_setup::cable_needs_restart(),
    };
    Ok(assess(&devices, driver))
}

impl AudioService {
    pub fn first_run(&self) -> FirstRunState {
        FirstRunState::from_value_lenient(self.ui_prefs().get(FIRST_RUN_KEY))
    }

    fn store_first_run(&mut self, state: &FirstRunState) -> Result<(), ServiceError> {
        let mut prefs = self.ui_prefs();
        prefs[FIRST_RUN_KEY] =
            serde_json::to_value(state).map_err(|error| ServiceError::SettingsIo {
                action: "store the first-run progress",
                reason: error.to_string(),
            })?;
        self.set_ui_prefs(prefs)
    }

    /// Reconciles the progress with `report` (see [`probe_components`]) and returns both.
    pub fn first_run_status(
        &mut self,
        report: ComponentReport,
        boot_unix: u64,
    ) -> Result<FirstRunStatus, ServiceError> {
        let mut state = self.first_run();
        if reconcile(&mut state, &report, boot_unix) {
            self.store_first_run(&state)?;
        }
        Ok(FirstRunStatus {
            reboot_did_not_help: reboot_did_not_help(&state, boot_unix),
            state,
            components: report,
        })
    }

    pub fn update_first_run(
        &mut self,
        patch: FirstRunPatch,
    ) -> Result<FirstRunState, ServiceError> {
        let mut state = self.first_run();
        apply_patch(&mut state, patch);
        self.store_first_run(&state)?;
        Ok(state)
    }

    /// Notes that the installer is about to run, so an app closed meanwhile resumes correctly.
    pub fn first_run_setup_launched(&mut self) -> Result<(), ServiceError> {
        let mut state = self.first_run();
        state.cable = CablePhase::SetupRunning;
        state.last_attempt = None;
        self.store_first_run(&state)?;
        // The installer may end in a restart: do not leave this to the debounced save.
        self.flush()
    }

    pub fn first_run_record_install(
        &mut self,
        outcome: ElevatedOutcome,
        cable_before: CableAvailability,
        report: &ComponentReport,
        boot_unix: u64,
    ) -> Result<InstallResult, ServiceError> {
        let mut state = self.first_run();
        let result = record_install(&mut state, outcome, cable_before, report, boot_unix);
        self.store_first_run(&state)?;
        self.flush()?;
        Ok(result)
    }

    pub fn first_run_restart_setup(&mut self) -> Result<FirstRunState, ServiceError> {
        let mut state = self.first_run();
        restart_setup(&mut state);
        self.store_first_run(&state)?;
        Ok(state)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const BOOT: u64 = 1_700_000_000;
    const LATER_BOOT: u64 = BOOT + 3_600;
    const DRIVER: DriverProbe = DriverProbe {
        installed: true,
        needs_restart: false,
    };
    const NO_DRIVER: DriverProbe = DriverProbe {
        installed: false,
        needs_restart: false,
    };

    fn device(name: &str, flow: DeviceFlow, profile: Option<MicProfile>) -> DeviceInfo {
        DeviceInfo {
            id: name.to_owned(),
            name: name.to_owned(),
            flow,
            is_default: false,
            kind: fs_audio_engine::classify(flow, name),
            profile,
            output_risk: None,
            usb_key: None,
        }
    }

    fn full_system() -> Vec<DeviceInfo> {
        vec![
            device(
                "Microphone (FIFINE K688)",
                DeviceFlow::Capture,
                Some(MicProfile::FifineK688),
            ),
            device(
                "CABLE Output (VB-Audio Virtual Cable)",
                DeviceFlow::Capture,
                None,
            ),
            device(
                "CABLE Input (VB-Audio Virtual Cable)",
                DeviceFlow::Render,
                None,
            ),
            device(
                "CABLE In 16ch (VB-Audio Virtual Cable)",
                DeviceFlow::Render,
                None,
            ),
            device("Headphones (USB Audio)", DeviceFlow::Render, None),
        ]
    }

    fn without_cable() -> Vec<DeviceInfo> {
        full_system()
            .into_iter()
            .filter(|device| !device.name.contains("CABLE"))
            .collect()
    }

    fn report(cable: CableAvailability) -> ComponentReport {
        ComponentReport {
            cable,
            cable_input: cable == CableAvailability::Ready,
            cable_output: cable == CableAvailability::Ready,
            driver_installed: cable != CableAvailability::Missing,
            microphones: 1,
            k688: false,
            outputs: 1,
        }
    }

    #[test]
    fn a_complete_system_is_ready() {
        let report = assess(&full_system(), DRIVER);
        assert_eq!(report.cable, CableAvailability::Ready);
        assert!(report.cable_input && report.cable_output);
        assert_eq!(report.microphones, 1);
        assert!(report.k688);
        // Neither cable render endpoint can carry monitoring.
        assert_eq!(report.outputs, 1);
        assert!(report.all_ready());
    }

    #[test]
    fn the_cable_is_missing_or_waiting_for_a_restart() {
        assert_eq!(
            assess(&without_cable(), NO_DRIVER).cable,
            CableAvailability::Missing
        );
        assert_eq!(
            assess(&without_cable(), DRIVER).cable,
            CableAvailability::NeedsReboot
        );
        // One side only is not a usable cable.
        let mut half = without_cable();
        half.push(device(
            "CABLE Input (VB-Audio Virtual Cable)",
            DeviceFlow::Render,
            None,
        ));
        let report = assess(&half, NO_DRIVER);
        assert_eq!(report.cable, CableAvailability::Missing);
        assert!(report.cable_input && !report.cable_output);
        assert!(!report.all_ready());
    }

    #[test]
    fn no_microphone_and_no_output_are_reported() {
        let only_cable: Vec<DeviceInfo> = full_system()
            .into_iter()
            .filter(|device| device.name.contains("CABLE"))
            .collect();
        let report = assess(&only_cable, DRIVER);
        assert_eq!(report.cable, CableAvailability::Ready);
        assert_eq!(report.microphones, 0);
        assert_eq!(report.outputs, 0);
        assert!(!report.k688);
        assert!(!report.all_ready());
    }

    #[test]
    fn a_generic_microphone_is_not_a_k688() {
        let mut devices = full_system();
        devices[0] = device("Microphone (Blue Yeti)", DeviceFlow::Capture, None);
        let report = assess(&devices, DRIVER);
        assert_eq!(report.microphones, 1);
        assert!(!report.k688);
    }

    #[test]
    fn present_cable_clears_any_pending_state() {
        let mut state = FirstRunState {
            cable: CablePhase::RebootPending,
            reboot_boot_unix: Some(BOOT),
            last_attempt: Some(AttemptOutcome::Declined),
            ..FirstRunState::default()
        };
        assert!(reconcile(
            &mut state,
            &report(CableAvailability::Ready),
            LATER_BOOT
        ));
        assert_eq!(state.cable, CablePhase::Present);
        assert_eq!(state.reboot_boot_unix, None);
        assert_eq!(state.last_attempt, None);
        assert!(!reconcile(
            &mut state,
            &report(CableAvailability::Ready),
            LATER_BOOT
        ));
    }

    #[test]
    fn a_pending_restart_remembers_the_boot_and_notices_a_useless_restart() {
        let mut state = FirstRunState::default();
        reconcile(&mut state, &report(CableAvailability::NeedsReboot), BOOT);
        assert_eq!(state.cable, CablePhase::RebootPending);
        assert_eq!(state.reboot_boot_unix, Some(BOOT));
        // Same session: still waiting, not a failure.
        assert!(!reconcile(
            &mut state,
            &report(CableAvailability::NeedsReboot),
            BOOT + 20
        ));
        assert!(!reboot_did_not_help(&state, BOOT + 20));
        // Restarted and still no endpoints.
        assert!(reboot_did_not_help(&state, LATER_BOOT));
        // Restarted and the endpoints are there.
        reconcile(&mut state, &report(CableAvailability::Ready), LATER_BOOT);
        assert_eq!(state.cable, CablePhase::Present);
        assert!(!reboot_did_not_help(&state, LATER_BOOT));
    }

    #[test]
    fn a_device_node_waiting_for_a_restart_wins_over_listed_endpoints() {
        let report = assess(
            &full_system(),
            DriverProbe {
                installed: true,
                needs_restart: true,
            },
        );
        assert_eq!(report.cable, CableAvailability::NeedsReboot);
        assert!(report.cable_input && report.cable_output);
        assert!(!report.all_ready());
    }

    #[test]
    fn a_restart_pending_in_this_session_survives_listed_endpoints() {
        let mut state = FirstRunState {
            cable: CablePhase::RebootPending,
            reboot_boot_unix: Some(BOOT),
            ..FirstRunState::default()
        };
        // Same Windows session (the app relaunched, the wizard rechecked): still pending.
        assert!(!reconcile(
            &mut state,
            &report(CableAvailability::Ready),
            BOOT + 30
        ));
        assert_eq!(state.cable, CablePhase::RebootPending);
        assert!(!reboot_did_not_help(&state, BOOT + 30));
        // After the restart the cable is simply there.
        assert!(reconcile(
            &mut state,
            &report(CableAvailability::Ready),
            LATER_BOOT
        ));
        assert_eq!(state.cable, CablePhase::Present);
    }

    #[test]
    fn the_user_may_go_on_without_the_restart() {
        let mut state = FirstRunState {
            cable: CablePhase::RebootPending,
            reboot_boot_unix: Some(BOOT),
            ..FirstRunState::default()
        };
        apply_patch(
            &mut state,
            FirstRunPatch {
                continue_without_restart: Some(true),
                ..FirstRunPatch::default()
            },
        );
        assert_eq!(state.cable, CablePhase::Present);
        assert_eq!(state.reboot_boot_unix, None);
        assert!(!reconcile(
            &mut state,
            &report(CableAvailability::Ready),
            BOOT + 30
        ));
        // Ignored when no restart is pending.
        let mut missing = FirstRunState {
            cable: CablePhase::Missing,
            ..FirstRunState::default()
        };
        apply_patch(
            &mut missing,
            FirstRunPatch {
                continue_without_restart: Some(true),
                ..FirstRunPatch::default()
            },
        );
        assert_eq!(missing.cable, CablePhase::Missing);
    }

    #[test]
    fn the_old_discord_step_resumes_as_apps() {
        let state = FirstRunState::from_value_lenient(Some(&json!({
            "stage": "quick_setup",
            "quick_step": "discord"
        })));
        assert_eq!(state.quick_step, QuickSetupStep::Apps);
        assert_eq!(
            serde_json::to_value(state.quick_step).unwrap(),
            json!("apps")
        );
    }

    #[test]
    fn an_app_closed_during_the_installer_resumes_from_what_is_there() {
        let running = || FirstRunState {
            cable: CablePhase::SetupRunning,
            ..FirstRunState::default()
        };
        let mut nothing = running();
        reconcile(&mut nothing, &report(CableAvailability::Missing), BOOT);
        assert_eq!(nothing.cable, CablePhase::Missing);
        assert_eq!(nothing.last_attempt, Some(AttemptOutcome::Interrupted));

        let mut installed = running();
        reconcile(
            &mut installed,
            &report(CableAvailability::NeedsReboot),
            BOOT,
        );
        assert_eq!(installed.cable, CablePhase::RebootPending);

        let mut ready = running();
        reconcile(&mut ready, &report(CableAvailability::Ready), BOOT);
        assert_eq!(ready.cable, CablePhase::Present);
    }

    #[test]
    fn a_skipped_cable_stays_skipped_until_it_appears() {
        let mut state = FirstRunState {
            cable: CablePhase::Skipped,
            ..FirstRunState::default()
        };
        reconcile(&mut state, &report(CableAvailability::Missing), BOOT);
        assert_eq!(state.cable, CablePhase::Skipped);
        reconcile(&mut state, &report(CableAvailability::NeedsReboot), BOOT);
        assert_eq!(state.cable, CablePhase::Skipped);
        reconcile(&mut state, &report(CableAvailability::Ready), BOOT);
        assert_eq!(state.cable, CablePhase::Present);
    }

    #[test]
    fn install_outcomes() {
        let launched = || FirstRunState {
            cable: CablePhase::SetupRunning,
            ..FirstRunState::default()
        };
        let finished = ElevatedOutcome::Finished { exit_code: 0 };

        let mut state = launched();
        let result = record_install(
            &mut state,
            ElevatedOutcome::Declined,
            CableAvailability::Missing,
            &report(CableAvailability::Missing),
            BOOT,
        );
        assert_eq!(result, InstallResult::Declined);
        assert_eq!(state.cable, CablePhase::Missing);
        assert_eq!(state.last_attempt, Some(AttemptOutcome::Declined));

        let mut state = launched();
        let result = record_install(
            &mut state,
            finished,
            CableAvailability::Missing,
            &report(CableAvailability::Missing),
            BOOT,
        );
        assert_eq!(result, InstallResult::NotInstalled);
        assert_eq!(state.last_attempt, Some(AttemptOutcome::NotInstalled));

        let mut state = launched();
        let result = record_install(
            &mut state,
            finished,
            CableAvailability::Missing,
            &report(CableAvailability::NeedsReboot),
            BOOT,
        );
        assert_eq!(result, InstallResult::RebootNeeded);
        assert_eq!(state.cable, CablePhase::RebootPending);
        assert_eq!(state.reboot_boot_unix, Some(BOOT));

        // A fresh install whose endpoints show up at once still waits for the restart
        // VB-Audio's installer asks for.
        let mut state = launched();
        let result = record_install(
            &mut state,
            finished,
            CableAvailability::Missing,
            &report(CableAvailability::Ready),
            BOOT,
        );
        assert_eq!(result, InstallResult::RebootNeeded);
        assert_eq!(state.cable, CablePhase::RebootPending);
        assert_eq!(state.reboot_boot_unix, Some(BOOT));

        // A reinstall over a working cable needs nothing more.
        let mut state = launched();
        let result = record_install(
            &mut state,
            finished,
            CableAvailability::Ready,
            &report(CableAvailability::Ready),
            BOOT,
        );
        assert_eq!(result, InstallResult::Installed);
        assert_eq!(state.cable, CablePhase::Present);

        // The installer's exit code asks for a restart.
        let mut state = launched();
        let result = record_install(
            &mut state,
            ElevatedOutcome::Finished { exit_code: 3010 },
            CableAvailability::Ready,
            &report(CableAvailability::Ready),
            BOOT,
        );
        assert_eq!(result, InstallResult::RebootNeeded);
        assert_eq!(state.cable, CablePhase::RebootPending);

        // Declined, but an earlier install left the driver waiting for a restart.
        let mut state = launched();
        let result = record_install(
            &mut state,
            ElevatedOutcome::Declined,
            CableAvailability::Missing,
            &report(CableAvailability::NeedsReboot),
            BOOT,
        );
        assert_eq!(result, InstallResult::RebootNeeded);
    }

    #[test]
    fn patches_skip_and_unskip_the_cable() {
        let mut state = FirstRunState {
            cable: CablePhase::Missing,
            reminder_dismissed: true,
            ..FirstRunState::default()
        };
        apply_patch(
            &mut state,
            FirstRunPatch {
                cable_skipped: Some(true),
                stage: Some(FirstRunStage::QuickSetup),
                ..FirstRunPatch::default()
            },
        );
        assert_eq!(state.cable, CablePhase::Skipped);
        assert_eq!(state.stage, FirstRunStage::QuickSetup);
        assert!(!state.reminder_dismissed);
        apply_patch(
            &mut state,
            FirstRunPatch {
                cable_skipped: Some(false),
                ..FirstRunPatch::default()
            },
        );
        assert_eq!(state.cable, CablePhase::Unknown);
        // A present cable cannot be skipped.
        let mut present = FirstRunState {
            cable: CablePhase::Present,
            ..FirstRunState::default()
        };
        apply_patch(
            &mut present,
            FirstRunPatch {
                cable_skipped: Some(true),
                ..FirstRunPatch::default()
            },
        );
        assert_eq!(present.cable, CablePhase::Present);
    }

    #[test]
    fn implausible_noise_floors_are_dropped() {
        let mut state = FirstRunState::default();
        for db in [f32::NAN, 5.0, -500.0] {
            apply_patch(
                &mut state,
                FirstRunPatch {
                    noise_floor_db: Some(db),
                    ..FirstRunPatch::default()
                },
            );
            assert_eq!(state.noise_floor_db, None);
        }
        apply_patch(
            &mut state,
            FirstRunPatch {
                noise_floor_db: Some(-62.5),
                ..FirstRunPatch::default()
            },
        );
        assert_eq!(state.noise_floor_db, Some(-62.5));
    }

    #[test]
    fn running_the_setup_again_offers_a_skipped_cable_and_keeps_the_tour() {
        let mut state = FirstRunState {
            stage: FirstRunStage::Done,
            quick_step: QuickSetupStep::Apps,
            completed: true,
            tour_done: true,
            cable: CablePhase::Skipped,
            reminder_dismissed: true,
            ..FirstRunState::default()
        };
        restart_setup(&mut state);
        assert_eq!(state.stage, FirstRunStage::Components);
        assert_eq!(state.quick_step, QuickSetupStep::Mic);
        assert_eq!(state.cable, CablePhase::Unknown);
        assert!(state.completed && state.tour_done);
        assert!(!state.reminder_dismissed);
    }

    #[test]
    fn stored_progress_is_read_leniently() {
        assert_eq!(
            FirstRunState::from_value_lenient(None),
            FirstRunState::default()
        );
        assert_eq!(
            FirstRunState::from_value_lenient(Some(&json!("garbage"))),
            FirstRunState::default()
        );
        let partial = FirstRunState::from_value_lenient(Some(&json!({
            "stage": "tour",
            "cable": "present",
            "reboot_boot_unix": 5,
            "unknown_field": true
        })));
        assert_eq!(partial.stage, FirstRunStage::Tour);
        assert_eq!(partial.cable, CablePhase::Present);
        // Only a pending restart keeps its boot time.
        assert_eq!(partial.reboot_boot_unix, None);
    }

    /// The real devices and driver of this machine (VB-Cable installed, a microphone and
    /// headphones connected).
    #[cfg(windows)]
    #[test]
    #[ignore = "depends on the machine: run where VB-Cable and a microphone are present"]
    fn the_real_system_is_ready() {
        let report = probe_components().unwrap();
        println!("{report:?}");
        assert_eq!(report.cable, CableAvailability::Ready);
        assert!(report.driver_installed);
        assert!(report.microphones > 0);
        assert!(report.outputs > 0);
    }

    #[test]
    fn the_service_keeps_the_progress_out_of_reach_of_frontend_saves() {
        let mut service = AudioService::new();
        service
            .update_first_run(FirstRunPatch {
                stage: Some(FirstRunStage::Tour),
                ..FirstRunPatch::default()
            })
            .unwrap();
        service
            .set_frontend_ui_prefs(json!({ "theme": "dark", FIRST_RUN_KEY: {} }))
            .unwrap();
        assert_eq!(service.first_run().stage, FirstRunStage::Tour);
        assert_eq!(service.ui_prefs()["theme"], "dark");

        let status = service
            .first_run_status(report(CableAvailability::NeedsReboot), BOOT)
            .unwrap();
        assert_eq!(status.state.cable, CablePhase::RebootPending);
        assert!(!status.reboot_did_not_help);
        let status = service
            .first_run_status(report(CableAvailability::NeedsReboot), LATER_BOOT)
            .unwrap();
        assert!(status.reboot_did_not_help);
    }
}
