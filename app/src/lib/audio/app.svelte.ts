// Application lifecycle: starts every store once, tracks whether the backend is reachable and
// exposes the version. The layout calls `app.start()` on mount and `app.stop()` on teardown.
//
// Store pattern used across the app: each store is a class instance exported as a module
// singleton (`engine`, `chain`, `presets`, `visual`, `notices`, `preferences`, `app`). Components
// import the singleton directly; there is no context to thread through. Stores keep their own
// backend subscriptions in `init()` / `dispose()`; `app.start()` runs them all.
import { audioApi } from "./api";
import { appProfiles } from "./app-profiles.svelte";
import { backendMode, type BackendMode } from "./backend";
import { attempt } from "./errors";
import { chain } from "./chain.svelte";
import { characters } from "./characters.svelte";
import { engine } from "./engine.svelte";
import { impulseResponses } from "./impulse-responses.svelte";
import { micHardware } from "./mic-hardware.svelte";
import { notices } from "./notices.svelte";
import { preferences } from "./prefs.svelte";
import { presets } from "./presets.svelte";
import { soundboard } from "./soundboard.svelte";
import { visual } from "./visual.svelte";
import { firstRun } from "$lib/setup/first-run.svelte";

export type AppPhase = "loading" | "ready" | "unreachable";

export class AppStore {
  phase = $state<AppPhase>("loading");
  /** Application version from `app_info`; null until known. */
  version = $state<string | null>(null);
  readonly mode: BackendMode = backendMode;

  #running = false;

  /** Initialises every store. Safe to call again after `stop()` (the retry button does). */
  async start(): Promise<void> {
    if (this.#running) return;
    this.#running = true;
    this.phase = "loading";
    if (this.mode === "none") {
      this.phase = "unreachable";
      return;
    }
    await Promise.all([
      preferences.init(),
      engine.init(),
      chain.init(),
      presets.init(),
      characters.init(),
      soundboard.init(),
      impulseResponses.init(),
      visual.init(),
      notices.init(),
      micHardware.init(),
      appProfiles.init(),
      this.#loadVersion(),
    ]);
    this.phase = engine.loaded && chain.loaded ? "ready" : "unreachable";
    // After the other stores: the first run reads devices, presets and the engine.
    if (this.phase === "ready") await firstRun.init();
  }

  stop(): void {
    if (!this.#running) return;
    this.#running = false;
    engine.dispose();
    chain.dispose();
    presets.dispose();
    characters.dispose();
    soundboard.dispose();
    impulseResponses.dispose();
    visual.dispose();
    notices.dispose();
    micHardware.dispose();
    appProfiles.dispose();
    firstRun.dispose();
    preferences.dispose();
  }

  async retry(): Promise<void> {
    this.stop();
    await this.start();
  }

  async quit(): Promise<void> {
    await preferences.flush();
    await attempt(() => audioApi.appQuit());
  }

  async #loadVersion(): Promise<void> {
    const info = await attempt(() => audioApi.appInfo());
    if (info.ok) this.version = info.value.version;
  }
}

export const app = new AppStore();
