// Window controls of the undecorated desktop window. `@tauri-apps/api/window` is imported on
// demand, so a plain browser (the dev mock, a production preview) never touches it.
import { backendMode, listen, type UnlistenFn } from "$lib/audio/backend";

/** True inside the Tauri shell, where the window controls exist. */
export const isDesktop = backendMode === "tauri";

/** Window event emitted by Tauri whenever the window is resized (maximised included). */
const RESIZE_EVENT = "tauri://resize";
/** Window event emitted when the window gains focus; showing it from the tray focuses it. */
const FOCUS_EVENT = "tauri://focus";

async function currentWindow() {
  const { getCurrentWindow } = await import("@tauri-apps/api/window");
  return getCurrentWindow();
}

export async function minimizeWindow(): Promise<void> {
  if (isDesktop) await (await currentWindow()).minimize();
}

export async function toggleMaximizeWindow(): Promise<void> {
  if (isDesktop) await (await currentWindow()).toggleMaximize();
}

/** Closes the window; with "close to tray" on, the backend hides it instead of quitting. */
export async function closeWindow(): Promise<void> {
  if (isDesktop) await (await currentWindow()).close();
}

/** Reports the maximised state now and after every resize; returns the unsubscribe function. */
export async function watchMaximized(onChange: (maximized: boolean) => void): Promise<UnlistenFn> {
  if (!isDesktop) return () => undefined;
  const window = await currentWindow();
  const report = () => void window.isMaximized().then(onChange);
  report();
  return listen<unknown>(RESIZE_EVENT, report);
}

/**
 * Reports whether the window is shown, now and whenever that may have changed. A launch at
 * sign-in keeps the window hidden in the tray; flows that should greet the user wait for this.
 */
export async function watchVisible(onChange: (visible: boolean) => void): Promise<UnlistenFn> {
  const fromDocument = () => onChange(document.visibilityState === "visible");
  if (!isDesktop) {
    fromDocument();
    document.addEventListener("visibilitychange", fromDocument);
    return () => document.removeEventListener("visibilitychange", fromDocument);
  }
  const window = await currentWindow();
  const report = () => void window.isVisible().then(onChange, () => undefined);
  report();
  document.addEventListener("visibilitychange", report);
  const unlisten = await listen<unknown>(FOCUS_EVENT, report);
  return () => {
    unlisten();
    document.removeEventListener("visibilitychange", report);
  };
}
