// The wizard's flow: which screen shows, the user's choices and the running job.
import { setLocale } from "$lib/i18n/index.svelte";
import * as api from "./api";
import type { Progress, SetupError, SetupInfo } from "./api";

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

  dialog = $state<Dialog>(null);
  /** The graceful quit did not work: offer to force it. */
  stubborn = $state(false);
  closingApp = $state(false);
  error = $state<SetupError | null>(null);

  /** What to run once the running Koda FX is closed, and what Retry on the error screen does. */
  private pending: (() => void) | null = null;
  private retry: (() => void) | null = null;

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

  private beginJob(): void {
    this.progress = { step: "prepare", fraction: 0 };
    this.cancelling = false;
    this.screen = "progress";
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
      this.screen = "done";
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
      this.screen = "removed";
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
    return this.screen === "progress" && this.job === "install" && this.fresh && !this.cancelling;
  }

  requestClose(): void {
    if (this.screen !== "progress") {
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
