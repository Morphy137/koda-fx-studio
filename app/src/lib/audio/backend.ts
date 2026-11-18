// The transport under every command and event: the Tauri bridge in the desktop app, a simulated
// engine in a plain browser during development (`npm run dev`), and a "no backend" stub in a
// production build opened without Tauri (every call rejects, nothing crashes).
import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { listen as tauriListen, type UnlistenFn } from "@tauri-apps/api/event";
import { BACKEND_UNAVAILABLE_CODE } from "./errors";
import type { MockBackend } from "./mock/backend";

export type BackendMode = "tauri" | "mock" | "none";
export type { UnlistenFn };

function detectMode(): BackendMode {
  if (typeof window !== "undefined" && "__TAURI_INTERNALS__" in window) return "tauri";
  return import.meta.env.DEV ? "mock" : "none";
}

export const backendMode: BackendMode = detectMode();

let mockLoading: Promise<MockBackend> | null = null;

/** Loads the simulated engine. The branch is removed from production bundles. */
function loadMock(): Promise<MockBackend> {
  if (!import.meta.env.DEV) return Promise.reject(new Error("The mock backend is development-only."));
  mockLoading ??= import("./mock/backend").then((module) => module.mockBackend);
  return mockLoading;
}

const unavailable = () => ({
  code: BACKEND_UNAVAILABLE_CODE,
  message: "No backend is connected.",
});

export async function invoke<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  switch (backendMode) {
    case "tauri":
      return tauriInvoke<T>(command, args);
    case "mock":
      return (await loadMock()).invoke<T>(command, args);
    default:
      throw unavailable();
  }
}

export async function listen<T>(event: string, handler: (payload: T) => void): Promise<UnlistenFn> {
  switch (backendMode) {
    case "tauri":
      return tauriListen<T>(event, (message) => handler(message.payload));
    case "mock":
      return (await loadMock()).listen<T>(event, handler);
    default:
      return () => undefined;
  }
}
