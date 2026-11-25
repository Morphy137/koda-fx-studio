// Shapes of the first-run commands (see `crates/core-service/src/first_run.rs`).
export type FirstRunStage = "components" | "quick_setup" | "tour" | "done";
export type QuickSetupStep = "mic" | "noise" | "preset" | "apps";
export type CablePhase = "unknown" | "present" | "missing" | "setup_running" | "reboot_pending" | "skipped";
export type AttemptOutcome = "declined" | "not_installed" | "interrupted";
export type CableAvailability = "ready" | "needs_reboot" | "missing";
export type InstallResult = "installed" | "reboot_needed" | "declined" | "not_installed";

export interface FirstRunState {
  stage: FirstRunStage;
  quick_step: QuickSetupStep;
  completed: boolean;
  tour_done: boolean;
  cable: CablePhase;
  reboot_boot_unix: number | null;
  reminder_dismissed: boolean;
  last_attempt: AttemptOutcome | null;
  noise_floor_db: number | null;
}

export interface FirstRunPatch {
  stage?: FirstRunStage;
  quick_step?: QuickSetupStep;
  completed?: boolean;
  tour_done?: boolean;
  reminder_dismissed?: boolean;
  noise_floor_db?: number;
  cable_skipped?: boolean;
  continue_without_restart?: boolean;
}

export interface ComponentReport {
  cable: CableAvailability;
  cable_input: boolean;
  cable_output: boolean;
  driver_installed: boolean;
  microphones: number;
  k688: boolean;
  outputs: number;
}

export interface FirstRunStatus {
  state: FirstRunState;
  components: ComponentReport;
  reboot_did_not_help: boolean;
}

export interface PackCandidate {
  path: string;
  modified_unix: number;
  size: number;
}

export const DEFAULT_FIRST_RUN_STATE: FirstRunState = {
  stage: "components",
  quick_step: "mic",
  completed: false,
  tour_done: false,
  cable: "unknown",
  reboot_boot_unix: null,
  reminder_dismissed: false,
  last_attempt: null,
  noise_floor_db: null,
};
