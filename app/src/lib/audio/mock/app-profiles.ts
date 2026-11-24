// Simulated per-app profiles: rules are kept in memory and nothing ever switches (the browser
// cannot see processes). `window.__appProfiles.status(rule_id)` fakes an active profile.
import type { ActiveProfileStatus, AppProfilesConfig } from "../app-profiles.svelte";

const MOCK_RUNNING_APPS = ["Discord.exe", "notepad.exe", "obs64.exe", "VALORANT.exe"];

export function createAppProfilesMock(emit: (event: string, payload: unknown) => void) {
  let config: AppProfilesConfig = { enabled: false, rules: [] };
  let status: ActiveProfileStatus | null = null;

  if (typeof window !== "undefined") {
    (window as unknown as Record<string, unknown>).__appProfiles = {
      status(ruleId: string | null) {
        const rule = config.rules.find((entry) => entry.id === ruleId);
        status = rule
          ? { rule_id: rule.id, process: rule.process, preset: rule.preset, character: rule.character, overridden: false }
          : null;
        emit("app-profiles://status", status);
      },
    };
  }

  return {
    app_profiles_get: () => config,
    app_profiles_set: (args: Record<string, unknown>) => {
      config = structuredClone(args.config as AppProfilesConfig);
      return config;
    },
    app_profiles_status: () => status,
    app_profiles_running_apps: () => MOCK_RUNNING_APPS,
  };
}
