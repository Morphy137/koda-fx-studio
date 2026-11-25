// The wizard's flow: which screen shows, the user's choices and the running job.
import { setLocale } from "$lib/i18n/index.svelte";
import * as api from "./api";
import type { Progress, SetupError, SetupInfo, Step } from "./api";

export type Screen =
  | "loading"
  | "welcome"
  | "options"
  | "progress"
  | "done"
  | "maintenance"
  | "uninstall"
  | "removed"
  | "cancelled"
  | "error";

/** What the running or finished job does. */
export type JobKind = "install" | "update" | "repair" | "uninstall";
export type Dialog = "running" | "downgrade" | "confirm_quit" | null;

export const INSTALL_STEPS: Step[] = ["prepare", "unpack", "copy", "shortcuts", "finish"];
export const UNINSTALL_STEPS: Step[] = ["prepare", "remove", "cleanup", "finish"];

/** Pause between steps ticked off after the installer returned, so each one is seen finishing. */
const STEP_STAGGER_MS = 220;
/** Seconds the completed summary waits before moving on by itself. */
export const AUTO_CONTINUE_SECONDS = 5;

function delay(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

class Wizard {
  screen = $state<Screen>("loading");
  info = $state<SetupInfo | null>(null);

  folder = $state("");
  folderError = $state<SetupError | null>(null);
  desktopShortcut = $state(true);
  launchAtLogin = $state(false);
  deleteData = $state(false);

  job = $state<JobKind>("install");
  progress = $state<Progress>({ step: "prepare", fraction: 0 });
  cancelling = $state(false);
  busy = $state(false);
  /** The job succeeded and every step is ticked: the progress screen shows its summary. */
  completed = $state(false);
  /** Seconds left before the summary moves on; null once the user took over. */
  countdown = $state<number | null>(null);

  dialog = $state<Dialog>(null);
  /** The graceful quit did not work: offer to force it. */
  stubborn = $state(false);
  closingApp = $state(false);
  error = $state<SetupError | null>(null);

  /** What to run once the running Koda FX is closed, and what Retry on the error screen does. */
  private pending: (() => void) | null = null;
  private retry: (() => void) | null = null;
  private countdownTimer: ReturnType<typeof setInterval> | null = null;
  private afterSummary: Screen = "done";

  /** The folder the job works on: the existing install's, or the chosen one. */
  get targetFolder(): string {
    return this.info?.installed?.location ?? this.folder;
  }

  get fresh(): boolean {
    return this.info?.installed == null;
  }

  async start(): Promise<void> {
    await api.onProgress((progress) => {
      // Progress only moves forward, whatever order the events arrive in.
      if (progress.fraction >= this.progress.fraction) this.progress = progress;
    });
    await api.onCloseRequested(() => this.requestClose());
    await this.refresh();
    if (this.info) setLocale(this.info.language);
    await api.showWindow();
  }

  /** Reads what is installed and picks the first screen. */
  async refresh(): Promise<void> {
    const info = await api.setupInfo();
    this.info = info;
    this.folder ||= info.default_folder;
    if (!info.payload_available) {
      this.fail({ code: "no_payload" }, null);
    } else {
      this.screen = info.installed ? "maintenance" : "welcome";
    }
  }

  go(screen: Screen): void {
    this.folderError = null;
    this.screen = screen;
  }

  async pickFolder(): Promise<void> {
    const picked = await api.pickFolder(this.folder);
    if (picked) {
      this.folder = picked;
      this.folderError = null;
    }
  }

  resetFolder(): void {
    if (this.info) this.folder = this.info.default_folder;
    this.folderError = null;
  }

  /** Fresh install from the welcome or options screen. */
  async installFresh(): Promise<void> {
    this.busy = true;
    try {
      await api.checkFolder(this.folder);
    } catch (error) {
      this.busy = false;
      this.folderError = api.asSetupError(error);
      this.screen = "options";
      return;
    }
    this.busy = false;
    this.job = "install";
    this.whenClosed(() => void this.runInstall());
  }

  /** Update, repair or downgrade from the maintenance screen. */
  maintain(): void {
    const change = this.info?.change;
    if (change === "downgrade") {
      this.dialog = "downgrade";
      return;
    }
    this.job = change === "same" ? "repair" : "update";
    this.whenClosed(() => void this.runInstall());
  }

  confirmDowngrade(): void {
    this.dialog = null;
    this.job = "update";
    this.whenClosed(() => void this.runInstall());
  }

  uninstall(): void {
    this.job = "uninstall";
    this.whenClosed(() => void this.runUninstall());
  }

  /** Runs `next` now, or after the user closed the running Koda FX. */
  private async whenClosed(next: () => void): Promise<void> {
    const folder = this.targetFolder;
    if (folder && this.info?.installed && (await api.isAppRunning(folder))) {
      this.pending = next;
      this.stubborn = false;
      this.dialog = "running";
      return;
    }
    next();
  }

  async closeApp(force: boolean): Promise<void> {
    this.closingApp = true;
    const closed = await api.closeApp(this.targetFolder, force);
    this.closingApp = false;
    if (closed) this.continuePending();
    else this.stubborn = true;
  }

  async retryClosed(): Promise<void> {
    if (await api.isAppRunning(this.targetFolder)) this.stubborn = true;
    else this.continuePending();
  }

  private continuePending(): void {
    const next = this.pending;
    this.pending = null;
    this.dialog = null;
    next?.();
  }

  dismissDialog(): void {
    this.dialog = null;
    this.pending = null;
  }

  get steps(): Step[] {
    return this.job === "uninstall" ? UNINSTALL_STEPS : INSTALL_STEPS;
  }

  private beginJob(): void {
    this.stopCountdown();
    this.progress = { step: "prepare", fraction: 0 };
    this.cancelling = false;
    this.completed = false;
    this.screen = "progress";
  }

  /**
   * The installer can return before the last progress events arrive: tick off the remaining
   * steps one by one, then show the summary that continues to `next`.
   */
  private async finishJob(next: Screen): Promise<void> {
    const steps = this.steps;
    for (let index = Math.max(0, steps.indexOf(this.progress.step)) + 1; index < steps.length; index += 1) {
      await delay(STEP_STAGGER_MS);
      this.progress = { step: steps[index], fraction: Math.max(this.progress.fraction, index / steps.length) };
    }
    await delay(STEP_STAGGER_MS);
    this.progress = { step: steps[steps.length - 1], fraction: 1 };
    this.completed = true;
    this.afterSummary = next;
    this.countdown = AUTO_CONTINUE_SECONDS;
    this.countdownTimer = setInterval(() => {
      if (this.countdown === null) return;
      this.countdown -= 1;
      if (this.countdown <= 0) this.continueFromSummary();
    }, 1000);
  }

  private stopCountdown(): void {
    if (this.countdownTimer !== null) clearInterval(this.countdownTimer);
    this.countdownTimer = null;
  }

  /** Any interaction with the summary stops the automatic move: the user continues by hand. */
  holdCountdown(): void {
    if (this.countdown === null) return;
    this.stopCountdown();
    this.countdown = null;
  }

  continueFromSummary(): void {
    this.stopCountdown();
    this.countdown = null;
    this.completed = false;
    this.screen = this.afterSummary;
  }

  private async runInstall(): Promise<void> {
    this.beginJob();
    // Only "on" is handed off: "off" must not override the setting kept from an earlier install.
    const launchAtLogin = this.fresh && this.launchAtLogin ? true : null;
    try {
      await api.install({
        folder: this.targetFolder,
        desktop_shortcut: this.desktopShortcut,
        launch_at_login: launchAtLogin,
      });
      const installed = this.info?.installed;
      this.info = await api.setupInfo();
      // Keep the job's wording ("updated", "repaired") although `info` now says "same".
      if (installed == null) this.job = "install";
      await this.finishJob("done");
    } catch (raw) {
      const error = api.asSetupError(raw);
      if (error.code === "cancelled") this.screen = "cancelled";
      else if (error.code === "app_running") this.whenClosedAfterError(() => void this.runInstall());
      else this.fail(error, () => void this.runInstall());
    }
  }

  private async runUninstall(): Promise<void> {
    this.beginJob();
    try {
      await api.uninstall(this.deleteData);
      await this.finishJob("removed");
    } catch (raw) {
      const error = api.asSetupError(raw);
      if (error.code === "app_running") this.whenClosedAfterError(() => void this.runUninstall());
      else this.fail(error, () => void this.runUninstall());
    }
  }

  private whenClosedAfterError(next: () => void): void {
    this.screen = this.fresh ? "options" : "maintenance";
    this.pending = next;
    this.stubborn = false;
    this.dialog = "running";
  }

  private fail(error: SetupError, retry: (() => void) | null): void {
    this.error = error;
    this.retry = retry;
    this.screen = "error";
  }

  get canRetry(): boolean {
    return this.retry !== null;
  }

  retryFailed(): void {
    const retry = this.retry;
    this.retry = null;
    retry?.();
  }

  /** Only a fresh install can be stopped; it is then rolled back. */
  get cancellable(): boolean {
    return (
      this.screen === "progress" && this.job === "install" && this.fresh && !this.cancelling && !this.completed
    );
  }

  requestClose(): void {
    if (this.screen !== "progress" || this.completed) {
      void api.quit();
      return;
    }
    if (this.cancellable) this.dialog = "confirm_quit";
  }

  async confirmCancel(): Promise<void> {
    this.dialog = null;
    this.cancelling = true;
    await api.cancelInstall();
  }

  async launchAndQuit(): Promise<void> {
    try {
      await api.launchApp();
      await api.quit();
    } catch (raw) {
      this.fail(api.asSetupError(raw), () => void this.launchAndQuit());
    }
  }
}

export const wizard = new Wizard();
