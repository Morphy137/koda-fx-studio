// First-run store: the persisted progress (backend `first_run`), the wizard and the tour.
//
// - The components check is passed silently when the first check finds everything; otherwise
//   the wizard opens on the screen `componentsScreen` names and re-checks every couple of
//   seconds, so a microphone plugged in or a finished VB-Cable install moves it on by itself.
// - Nothing opens while the window is hidden (a launch at sign-in): the flow starts the next
//   time the window is shown.
// - "Later" closes the wizard for this session; it opens again at the next launch and a
//   title-bar reminder offers to continue meanwhile.
// - Every step is persisted as soon as it is reached, so closing the app (or restarting
//   Windows) resumes at the same place.
import { goto } from "$app/navigation";
import { page } from "$app/state";
import { firstRunApi } from "$lib/audio/api";
import { engine } from "$lib/audio/engine.svelte";
import { attempt, guarded, reportError } from "$lib/audio/errors";
import type { UnlistenFn } from "$lib/audio/backend";
import { watchVisible } from "$lib/shell/desktop-window";
import {
  autoStart,
  componentsScreen,
  initialInstall,
  installReducer,
  nextQuickStep,
  passesStraightThrough,
  prevQuickStep,
  type InstallEvent,
  type InstallState,
} from "./flow.js";
import { TOUR_STEPS, clampStep } from "./tour.js";
import type { FirstRunPatch, FirstRunState, FirstRunStatus, QuickSetupStep } from "./types";

/** How often the components check looks again while the wizard waits on it. */
const RECHECK_MS = 2000;
/** How often the Downloads folder is looked at while waiting for the driver pack. */
const PACK_POLL_MS = 2000;

export class FirstRunStore {
  status = $state.raw<FirstRunStatus | null>(null);
  wizardOpen = $state(false);
  /** The user chose "later" in this session. */
  postponed = $state(false);
  install = $state.raw<InstallState>(initialInstall());
  /** Index into `TOUR_STEPS` while the tour runs, else null. */
  tourIndex = $state<number | null>(null);
  visible = $state(false);
  busy = $state(false);

  state = $derived<FirstRunState | null>(this.status?.state ?? null);
  screen = $derived(componentsScreen(this.status));
  tourStep = $derived(this.tourIndex === null ? null : TOUR_STEPS[this.tourIndex]);
  /** What the title-bar alert reads. */
  issueSource = $derived.by(() => {
    const state = this.state;
    if (!state) return null;
    const unfinished = !this.wizardOpen && (state.stage === "components" || state.stage === "quick_setup");
    return { cable: state.cable, reminderDismissed: state.reminder_dismissed, unfinished };
  });

  #recheckTimer: ReturnType<typeof setInterval> | undefined;
  #packTimer: ReturnType<typeof setInterval> | undefined;
  #unwatch: UnlistenFn | null = null;
  #disposed = false;

  async init(): Promise<void> {
    this.#disposed = false;
    await this.refresh();
    const state = this.state;
    if (state?.stage === "components" && passesStraightThrough(this.status)) {
      await this.#patch({ stage: "quick_setup" });
    }
    const unwatch = await watchVisible((visible) => {
      this.visible = visible;
      this.#maybeAutoStart();
    });
    if (this.#disposed) unwatch();
    else this.#unwatch = unwatch;
  }

  dispose(): void {
    this.#disposed = true;
    this.#unwatch?.();
    this.#unwatch = null;
    this.#stopTimers();
  }

  async refresh(): Promise<void> {
    const result = await attempt(() => firstRunApi.status());
    if (!result.ok) return;
    const before = this.status?.components;
    this.status = result.value;
    // A microphone plugged in or a cable that appeared: the device pickers follow.
    if (before && JSON.stringify(before) !== JSON.stringify(result.value.components)) void engine.refreshDevices();
  }

  #maybeAutoStart(): void {
    if (this.wizardOpen || this.tourIndex !== null) return;
    const what = autoStart(this.state, { visible: this.visible, postponed: this.postponed });
    if (what === "wizard") this.openWizard();
    else if (what === "tour") void this.startTour();
  }

  async #patch(patch: FirstRunPatch): Promise<boolean> {
    const state = await guarded(() => firstRunApi.update(patch));
    if (!state || !this.status) return false;
    this.status = { ...this.status, state };
    return true;
  }

  /* --------------------------------------- wizard --------------------------------------- */

  openWizard(): void {
    this.postponed = false;
    this.install = initialInstall(this.state?.last_attempt ?? null);
    this.wizardOpen = true;
    this.#startRecheck();
  }

  /** "Later": closes the wizard; it comes back at the next launch. */
  later(): void {
    this.wizardOpen = false;
    this.postponed = true;
    this.#stopTimers();
  }

  /** Leaves the components check (everything there, or VB-Cable skipped). */
  async continueToQuickSetup(): Promise<void> {
    await this.#patch({ stage: "quick_setup" });
  }

  async goToQuickStep(step: QuickSetupStep): Promise<void> {
    await this.#patch({ quick_step: step });
  }

  async nextQuickStep(): Promise<void> {
    const step = this.state?.quick_step ?? "mic";
    const next = nextQuickStep(step);
    if (next) await this.goToQuickStep(next);
    else await this.finishQuickSetup();
  }

  async prevQuickStep(): Promise<void> {
    const previous = prevQuickStep(this.state?.quick_step ?? "mic");
    if (previous) await this.goToQuickStep(previous);
  }

  async saveNoiseFloor(floorDb: number): Promise<void> {
    await this.#patch({ noise_floor_db: floorDb });
  }

  /** End of the quick setup: the tour follows. */
  async finishQuickSetup(): Promise<void> {
    if (!(await this.#patch({ stage: "tour", completed: true }))) return;
    this.wizardOpen = false;
    this.#stopTimers();
    await this.startTour();
  }

  /** Skips the rest of the setup and the tour. */
  async skipAll(): Promise<void> {
    if (!(await this.#patch({ stage: "done", completed: true }))) return;
    this.wizardOpen = false;
    this.#stopTimers();
  }

  /* ----------------------------------- VB-Cable install ----------------------------------- */

  #dispatch(event: InstallEvent): void {
    this.install = installReducer(this.install, event);
    if (this.install.phase === "waiting") this.#startPackPoll();
    else this.#stopPackPoll();
  }

  async openDownloadPage(): Promise<void> {
    const result = await attempt(() => firstRunApi.openDownloadPage());
    if (!result.ok) reportError(result.error);
    this.#dispatch({ type: "open_page" });
    await this.#lookForPack();
  }

  /** "I already downloaded it": look in Downloads at once. */
  async lookForPack(): Promise<void> {
    this.#dispatch({ type: "open_page" });
    await this.#lookForPack();
  }

  async #lookForPack(): Promise<void> {
    const pack = await attempt(() => firstRunApi.findPack());
    if (pack.ok && pack.value) this.#dispatch({ type: "pack_found", pack: pack.value });
  }

  async pickPack(folder: boolean): Promise<void> {
    const path = await guarded(() => firstRunApi.pickPack(folder));
    if (path) this.#dispatch({ type: "picked", path });
  }

  async runInstaller(): Promise<void> {
    const pack = this.install.pack;
    if (!pack || this.install.phase === "installing") return;
    this.#dispatch({ type: "start" });
    const result = await attempt(() => firstRunApi.install(pack.path));
    if (result.ok) this.#dispatch({ type: "result", result: result.value });
    else this.#dispatch({ type: "error", code: result.error.code });
    await this.refresh();
  }

  backToIntro(): void {
    this.#dispatch({ type: "back" });
  }

  /** "I don't want a virtual microphone." */
  async skipCable(): Promise<void> {
    if (await this.#patch({ cable_skipped: true })) await this.refresh();
  }

  /** Offers VB-Cable again (from the reminder). */
  async unskipCable(): Promise<void> {
    if (await this.#patch({ cable_skipped: false })) await this.refresh();
  }

  /** The endpoints are listed: go on without the restart VB-Audio asked for. */
  async continueWithoutRestart(): Promise<void> {
    if (await this.#patch({ continue_without_restart: true })) await this.refresh();
  }

  async dismissCableReminder(): Promise<void> {
    await this.#patch({ reminder_dismissed: true });
  }

  /** Saves everything and restarts Windows; the flow resumes at the next launch. */
  async restartWindows(): Promise<void> {
    this.busy = true;
    await guarded(() => firstRunApi.restartWindows());
    this.busy = false;
  }

  #startRecheck(): void {
    clearInterval(this.#recheckTimer);
    this.#recheckTimer = setInterval(() => {
      if (this.wizardOpen && this.state?.stage === "components" && this.install.phase !== "installing") {
        void this.refresh();
      }
    }, RECHECK_MS);
  }

  #startPackPoll(): void {
    if (this.#packTimer !== undefined) return;
    this.#packTimer = setInterval(() => void this.#lookForPack(), PACK_POLL_MS);
  }

  #stopPackPoll(): void {
    clearInterval(this.#packTimer);
    this.#packTimer = undefined;
  }

  #stopTimers(): void {
    clearInterval(this.#recheckTimer);
    this.#recheckTimer = undefined;
    this.#stopPackPoll();
  }

  /* --------------------------------------- settings --------------------------------------- */

  /** "Run setup again". */
  async restartSetup(): Promise<void> {
    const state = await guarded(() => firstRunApi.restartSetup());
    if (!state) return;
    await this.refresh();
    this.openWizard();
  }

  /** "Replay tour". */
  async replayTour(): Promise<void> {
    await this.startTour();
  }

  /* ---------------------------------------- tour ---------------------------------------- */

  async startTour(index = 0): Promise<void> {
    this.wizardOpen = false;
    this.tourIndex = clampStep(index);
    await this.#showTourStep();
  }

  async tourGo(index: number): Promise<void> {
    if (this.tourIndex === null) return;
    this.tourIndex = clampStep(index);
    await this.#showTourStep();
  }

  async tourNext(): Promise<void> {
    if (this.tourIndex === null) return;
    if (this.tourIndex >= TOUR_STEPS.length - 1) await this.endTour();
    else await this.tourGo(this.tourIndex + 1);
  }

  async tourPrev(): Promise<void> {
    if (this.tourIndex !== null && this.tourIndex > 0) await this.tourGo(this.tourIndex - 1);
  }

  /** Finished or skipped: either way the tour is not offered again by itself. */
  async endTour(): Promise<void> {
    this.tourIndex = null;
    const stage = this.state?.stage;
    await this.#patch(stage === "tour" ? { stage: "done", tour_done: true, completed: true } : { tour_done: true });
  }

  async #showTourStep(): Promise<void> {
    const step = this.tourStep;
    if (step && page.url.pathname !== step.path) await goto(step.path);
  }
}

export const firstRun = new FirstRunStore();
