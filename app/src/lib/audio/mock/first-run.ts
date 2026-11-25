// Simulated first-run backend: the components the "system" has, the VB-Cable install and a
// restart, so every branch of the wizard can be walked in a plain browser. Mirrors the pure
// logic of `crates/core-service/src/first_run.rs` (kept deliberately small).
//
// Pick a situation from the console or the URL (`?setup=cable_missing`), then reload:
//   __fsMock.setup("ready" | "cable_missing" | "reboot_pending" | "reboot_stale" | "no_mic" | "no_output" | "done")
//   __fsMock.setupInstall("installed" | "reboot" | "declined" | "not_installed" | "untrusted")
//     ("installed": a fresh install whose endpoints appear at once; like the real backend, it
//     still asks for the restart VB-Audio requests, with "continue without restarting")
//   __fsMock.plugMic(true | false)     // hot-plug a microphone
import type { AudioDevice, ServiceError } from "../types";
import type {
  ComponentReport,
  FirstRunPatch,
  FirstRunState,
  FirstRunStatus,
  InstallResult,
  PackCandidate,
} from "$lib/setup/types";
import { DEFAULT_FIRST_RUN_STATE } from "$lib/setup/types";

const STORAGE_KEY = "fs.mock.firstrun";
const SCENARIO_PARAM = "setup";
const PACK_APPEARS_MS = 3500;
const INSTALL_MS = 1800;
const PACK_PATH = "C:\\Users\\you\\Downloads\\VBCABLE_Driver_Pack45.zip";
const PICKED_PATH = "D:\\Drivers\\VBCABLE_Driver_Pack45";

export const SETUP_SCENARIOS = ["ready", "cable_missing", "reboot_pending", "reboot_stale", "no_mic", "no_output", "done"] as const;
export type SetupScenario = (typeof SETUP_SCENARIOS)[number];
export type InstallSimulation = "installed" | "reboot" | "declined" | "not_installed" | "untrusted";

interface Sim {
  cable: "ready" | "missing" | "needs_reboot";
  microphones: boolean;
  outputs: boolean;
  boot: number;
  /** A restart turns a pending driver into active endpoints. */
  rebootHelps: boolean;
  packAvailable: boolean;
  install: InstallSimulation;
  state: FirstRunState;
}

const fail = (code: string, message = code): ServiceError => ({ code, message });
const delay = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

function fresh(): Sim {
  return {
    cable: "ready",
    microphones: true,
    outputs: true,
    boot: 1,
    rebootHelps: true,
    packAvailable: false,
    install: "installed",
    state: { ...DEFAULT_FIRST_RUN_STATE },
  };
}

function scenario(name: SetupScenario): Sim {
  const sim = fresh();
  switch (name) {
    case "cable_missing":
      sim.cable = "missing";
      break;
    case "reboot_pending":
    case "reboot_stale":
      sim.cable = "needs_reboot";
      sim.state.cable = "reboot_pending";
      sim.state.reboot_boot_unix = name === "reboot_stale" ? 0 : sim.boot;
      sim.rebootHelps = name === "reboot_pending";
      break;
    case "no_mic":
      sim.microphones = false;
      break;
    case "no_output":
      sim.outputs = false;
      break;
    case "done":
      sim.state = { ...sim.state, stage: "done", completed: true, tour_done: true, cable: "present" };
      break;
  }
  return sim;
}

function isCable(device: AudioDevice): boolean {
  return device.name.toLowerCase().includes("cable");
}

export class FirstRunMock {
  #sim: Sim = this.#load();
  #packTimer: ReturnType<typeof setTimeout> | undefined;

  /** The device list as the simulated system has it. */
  devices(all: readonly AudioDevice[]): AudioDevice[] {
    const sim = this.#sim;
    return all.filter((device) => {
      if (isCable(device)) return sim.cable === "ready";
      if (device.flow === "capture") return sim.microphones;
      return sim.outputs;
    });
  }

  commands(): Record<string, (args: Record<string, unknown>) => unknown> {
    return {
      first_run_status: () => this.#status(),
      first_run_update: (args) => this.#update(args.patch as FirstRunPatch),
      first_run_restart_setup: () => {
        const state = this.#sim.state;
        Object.assign(state, { stage: "components", quick_step: "mic", reminder_dismissed: false, last_attempt: null });
        if (state.cable === "skipped") state.cable = "unknown";
        this.#save();
        return state;
      },
      first_run_open_download_page: () => {
        console.info("[mock] open https://vb-audio.com/Cable/ — the pack 'downloads' in a few seconds");
        clearTimeout(this.#packTimer);
        this.#packTimer = setTimeout(() => {
          this.#sim.packAvailable = true;
          this.#save();
        }, PACK_APPEARS_MS);
      },
      first_run_find_pack: (): PackCandidate | null =>
        this.#sim.packAvailable ? { path: PACK_PATH, modified_unix: Math.floor(Date.now() / 1000), size: 1_200_000 } : null,
      first_run_pick_pack: (args) => (args.folder ? PICKED_PATH : `${PICKED_PATH}.zip`),
      first_run_install: () => this.#install(),
      first_run_restart_windows: () => {
        const sim = this.#sim;
        sim.boot += 1;
        if (sim.cable === "needs_reboot" && sim.rebootHelps) sim.cable = "ready";
        this.#save();
        console.info("[mock] Windows restarts");
        setTimeout(() => location.reload(), 600);
      },
    };
  }

  devTools() {
    return {
      setup: (name: SetupScenario) => {
        this.#sim = scenario(name);
        this.#save();
        location.reload();
      },
      setupInstall: (outcome: InstallSimulation) => {
        this.#sim.install = outcome;
        this.#save();
      },
      plugMic: (plugged = true) => {
        this.#sim.microphones = plugged;
        this.#save();
      },
    };
  }

  #report(): ComponentReport {
    const sim = this.#sim;
    return {
      cable: sim.cable,
      cable_input: sim.cable === "ready",
      cable_output: sim.cable === "ready",
      driver_installed: sim.cable !== "missing",
      microphones: sim.microphones ? 4 : 0,
      k688: sim.microphones,
      outputs: sim.outputs ? 2 : 0,
    };
  }

  #reconcile(): void {
    const { state, cable, boot } = this.#sim;
    if (cable === "ready") {
      const pendingThisBoot = state.cable === "reboot_pending" && state.reboot_boot_unix === boot;
      if (!pendingThisBoot) Object.assign(state, { cable: "present", reboot_boot_unix: null, last_attempt: null });
    } else if (cable === "needs_reboot") {
      if (state.cable !== "skipped" && state.cable !== "reboot_pending") {
        Object.assign(state, { cable: "reboot_pending", reboot_boot_unix: boot, last_attempt: null });
      }
    } else {
      if (state.cable === "setup_running") state.last_attempt = "interrupted";
      if (state.cable !== "skipped") state.cable = "missing";
      state.reboot_boot_unix = null;
    }
  }

  #status(): FirstRunStatus {
    this.#reconcile();
    this.#save();
    const { state, boot } = this.#sim;
    return {
      state,
      components: this.#report(),
      reboot_did_not_help: state.cable === "reboot_pending" && state.reboot_boot_unix !== null && state.reboot_boot_unix !== boot,
    };
  }

  #update(patch: FirstRunPatch): FirstRunState {
    const state = this.#sim.state;
    const { cable_skipped, continue_without_restart, ...rest } = patch;
    Object.assign(state, rest);
    if (continue_without_restart && state.cable === "reboot_pending") {
      Object.assign(state, { cable: "present", reboot_boot_unix: null });
    }
    if (cable_skipped === true && state.cable !== "present") {
      Object.assign(state, { cable: "skipped", reboot_boot_unix: null, reminder_dismissed: false });
    } else if (cable_skipped === false && state.cable === "skipped") {
      state.cable = "unknown";
    }
    this.#save();
    return state;
  }

  async #install(): Promise<InstallResult> {
    const sim = this.#sim;
    await delay(INSTALL_MS);
    if (sim.install === "untrusted") throw fail("setup.untrusted_installer", "Unknown signer");
    if (sim.install === "declined") {
      Object.assign(sim.state, { cable: "missing", last_attempt: "declined" });
      this.#save();
      return "declined";
    }
    if (sim.install === "not_installed") {
      Object.assign(sim.state, { cable: "missing", last_attempt: "not_installed" });
      this.#save();
      return "not_installed";
    }
    // A fresh install always waits for the restart VB-Audio asks for, endpoints listed or not.
    const wasReady = sim.cable === "ready";
    sim.cable = sim.install === "installed" ? "ready" : "needs_reboot";
    if (wasReady && sim.cable === "ready") {
      this.#reconcile();
      this.#save();
      return "installed";
    }
    Object.assign(sim.state, { cable: "reboot_pending", reboot_boot_unix: sim.boot, last_attempt: null });
    this.#save();
    return "reboot_needed";
  }

  #load(): Sim {
    const requested = new URLSearchParams(location.search).get(SCENARIO_PARAM);
    if (requested && (SETUP_SCENARIOS as readonly string[]).includes(requested)) {
      const sim = scenario(requested as SetupScenario);
      try {
        localStorage.setItem(STORAGE_KEY, JSON.stringify(sim));
      } catch {
        // Storage is optional for the mock.
      }
      return sim;
    }
    try {
      const raw = localStorage.getItem(STORAGE_KEY);
      if (raw) {
        const stored = JSON.parse(raw) as Partial<Sim>;
        return { ...fresh(), ...stored, state: { ...DEFAULT_FIRST_RUN_STATE, ...stored.state } };
      }
    } catch {
      // Fall back to a fresh first run.
    }
    return fresh();
  }

  #save(): void {
    try {
      localStorage.setItem(STORAGE_KEY, JSON.stringify(this.#sim));
    } catch {
      // Storage is optional for the mock.
    }
  }
}
