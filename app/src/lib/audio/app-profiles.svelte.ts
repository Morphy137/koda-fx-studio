// Per-app profiles: rules that switch the voice preset (and optionally the character) while a
// program runs or is in front. The backend watches the processes, applies and restores; this store
// edits the rules and mirrors the profile in effect (`app-profiles://status`).
import { invoke, listen, type UnlistenFn } from "./backend";
import { attempt, reportError } from "./errors";

export const APP_PROFILES_STATUS_EVENT = "app-profiles://status";

export type ProfileTrigger = "running" | "foreground";

export interface AppProfileRule {
  id: string;
  /** Executable file name, e.g. `VALORANT.exe`; matched case-insensitively, `.exe` optional. */
  process: string;
  preset: string;
  /** `null` leaves the voice character as it is. */
  character: string | null;
  enabled: boolean;
  trigger: ProfileTrigger;
}

export interface AppProfilesConfig {
  enabled: boolean;
  /** Highest priority first. */
  rules: AppProfileRule[];
}

export interface ActiveProfileStatus {
  rule_id: string;
  process: string;
  preset: string;
  character: string | null;
  /** The user changed the voice by hand while the rule is active. */
  overridden: boolean;
}

export class AppProfilesStore {
  config = $state.raw<AppProfilesConfig>({ enabled: false, rules: [] });
  status = $state.raw<ActiveProfileStatus | null>(null);
  runningApps = $state.raw<string[]>([]);

  #unlisten: UnlistenFn | null = null;
  #disposed = false;

  async init(): Promise<void> {
    this.#disposed = false;
    const unlisten = await listen<ActiveProfileStatus | null>(
      APP_PROFILES_STATUS_EVENT,
      (status) => (this.status = status),
    );
    if (this.#disposed) {
      unlisten();
      return;
    }
    this.#unlisten = unlisten;
    const [config, status] = await Promise.all([
      attempt(() => invoke<AppProfilesConfig>("app_profiles_get")),
      attempt(() => invoke<ActiveProfileStatus | null>("app_profiles_status")),
    ]);
    if (config.ok) this.config = config.value;
    if (status.ok) this.status = status.value;
  }

  dispose(): void {
    this.#disposed = true;
    this.#unlisten?.();
    this.#unlisten = null;
  }

  async refreshRunningApps(): Promise<void> {
    const result = await attempt(() => invoke<string[]>("app_profiles_running_apps"));
    if (result.ok) this.runningApps = result.value;
  }

  setEnabled(enabled: boolean): Promise<void> {
    return this.#save({ ...this.config, enabled });
  }

  /** Adds `rule`, or replaces the rule with the same id. */
  upsert(rule: AppProfileRule): Promise<void> {
    const exists = this.config.rules.some((entry) => entry.id === rule.id);
    const rules = exists
      ? this.config.rules.map((entry) => (entry.id === rule.id ? rule : entry))
      : [...this.config.rules, rule];
    return this.#save({ ...this.config, rules });
  }

  remove(id: string): Promise<void> {
    return this.#save({ ...this.config, rules: this.config.rules.filter((entry) => entry.id !== id) });
  }

  /** Moves a rule one place up (`-1`, higher priority) or down (`1`). */
  move(id: string, step: -1 | 1): Promise<void> {
    const rules = [...this.config.rules];
    const from = rules.findIndex((entry) => entry.id === id);
    const to = from + step;
    if (from < 0 || to < 0 || to >= rules.length) return Promise.resolve();
    [rules[from], rules[to]] = [rules[to], rules[from]];
    return this.#save({ ...this.config, rules });
  }

  async #save(next: AppProfilesConfig): Promise<void> {
    const previous = this.config;
    this.config = next;
    const result = await attempt(() => invoke<AppProfilesConfig>("app_profiles_set", { config: next }));
    if (result.ok) {
      this.config = result.value;
    } else {
      this.config = previous;
      reportError(result.error);
    }
  }
}

export const appProfiles = new AppProfilesStore();

export function newRuleId(): string {
  return crypto.randomUUID();
}
