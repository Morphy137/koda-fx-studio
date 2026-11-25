// Typed bridge to the Koda FX Setup backend (`tools/setup/src/commands.rs`). Outside Tauri (a
// plain browser, for design work) it answers with a mock; `?mock=maintenance`, `?mock=fail` or
// `?mock=fast` (the installer returns after two steps, like a quick real install) pick a scenario.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";

export type Change = "fresh" | "upgrade" | "same" | "downgrade" | "unknown";
export type Step = "prepare" | "unpack" | "copy" | "shortcuts" | "finish" | "remove" | "cleanup";

export interface Installed {
  version: string | null;
  location: string;
}

export interface SetupInfo {
  version: string;
  installed: Installed | null;
  change: Change;
  default_folder: string;
  language: "en" | "es";
  log_path: string;
  payload_available: boolean;
  needed_mb: number;
}

export interface InstallRequest {
  folder: string;
  desktop_shortcut: boolean;
  launch_at_login: boolean | null;
}

/** A backend error: `code` plus the details the message needs. */
export interface SetupError {
  code: string;
  [detail: string]: string | number;
}

export interface Progress {
  step: Step;
  fraction: number;
}

const inTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

export function asSetupError(error: unknown): SetupError {
  if (typeof error === "object" && error !== null && "code" in error) return error as SetupError;
  return { code: "unknown", detail: String(error) };
}

// ----------------------------------- Mock ----------------------------------
const mockScenario = typeof location === "undefined" ? "" : new URLSearchParams(location.search).get("mock") ?? "";
const progressListeners = new Set<(progress: Progress) => void>();

function delay(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

async function mockJob(steps: Step[]): Promise<void> {
  const reported = mockScenario === "fast" ? 2 : steps.length;
  for (let index = 0; index < reported; index += 1) {
    for (let tick = 0; tick < 6; tick += 1) {
      const fraction = (index + tick / 6) / steps.length;
      progressListeners.forEach((listener) => listener({ step: steps[index], fraction }));
      await delay(120);
    }
  }
  if (mockScenario === "fail") throw { code: "installer_failed", exit_code: 2 };
}

const mock = {
  info(): SetupInfo {
    const maintenance = mockScenario === "maintenance";
    return {
      version: "0.2.0",
      installed: maintenance ? { version: "0.1.0", location: "C:\\Users\\me\\AppData\\Local\\Koda FX" } : null,
      change: maintenance ? "upgrade" : "fresh",
      default_folder: "C:\\Users\\me\\AppData\\Local\\Koda FX",
      language: navigator.language.startsWith("es") ? "es" : "en",
      log_path: "C:\\Users\\me\\AppData\\Local\\KodaFX\\logs\\setup.log",
      payload_available: true,
      needed_mb: 54,
    };
  },
};

// ---------------------------------- Commands -------------------------------
export async function setupInfo(): Promise<SetupInfo> {
  return inTauri ? invoke<SetupInfo>("setup_info") : mock.info();
}

export async function checkFolder(folder: string): Promise<void> {
  if (inTauri) await invoke("setup_check_folder", { folder });
}

export async function pickFolder(current: string): Promise<string | null> {
  return inTauri ? invoke<string | null>("setup_pick_folder", { current }) : `${current} 2`;
}

export async function isAppRunning(folder: string): Promise<boolean> {
  return inTauri ? invoke<boolean>("setup_app_running", { folder }) : false;
}

export async function closeApp(folder: string, force: boolean): Promise<boolean> {
  return inTauri ? invoke<boolean>("setup_close_app", { folder, force }) : true;
}

export async function install(request: InstallRequest): Promise<void> {
  if (inTauri) await invoke("setup_install", { request });
  else await mockJob(["prepare", "unpack", "copy", "shortcuts", "finish"]);
}

export async function cancelInstall(): Promise<void> {
  if (inTauri) await invoke("setup_cancel");
}

export async function uninstall(deleteData: boolean): Promise<void> {
  if (inTauri) await invoke("setup_uninstall", { deleteData });
  else await mockJob(["prepare", "remove", "cleanup"]);
}

export async function launchApp(): Promise<void> {
  if (inTauri) await invoke("setup_launch");
}

export async function openLog(): Promise<void> {
  if (inTauri) await invoke("setup_open_log");
}

export async function showWindow(): Promise<void> {
  if (inTauri) await invoke("setup_ready");
}

export async function quit(): Promise<void> {
  if (inTauri) await invoke("setup_quit");
  else window.close();
}

export async function minimize(): Promise<void> {
  if (inTauri) await getCurrentWindow().minimize();
}

export async function onProgress(listener: (progress: Progress) => void): Promise<UnlistenFn> {
  if (!inTauri) {
    progressListeners.add(listener);
    return () => progressListeners.delete(listener);
  }
  return listen<Progress>("setup://progress", (event) => listener(event.payload));
}

/** The window's close button or Alt+F4: the backend never closes on its own. */
export async function onCloseRequested(listener: () => void): Promise<UnlistenFn> {
  if (!inTauri) return () => {};
  return listen("setup://close-requested", () => listener());
}
