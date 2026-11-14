// Synchronous mirror of the UI preferences in `localStorage`. It exists so the theme and the
// language are known before the first paint; the backend copy (`ui_prefs_get`) stays the source
// of truth and the preferences store keeps both in step. `app.html` reads the same key.

export const UI_PREFS_STORAGE_KEY = "fs.ui-prefs";

export type StoredPrefs = Record<string, unknown>;

export function readStoredPrefs(): StoredPrefs {
  try {
    const raw = localStorage.getItem(UI_PREFS_STORAGE_KEY);
    const parsed: unknown = raw ? JSON.parse(raw) : null;
    return typeof parsed === "object" && parsed !== null && !Array.isArray(parsed)
      ? (parsed as StoredPrefs)
      : {};
  } catch {
    return {};
  }
}

export function writeStoredPrefs(prefs: StoredPrefs): void {
  try {
    localStorage.setItem(UI_PREFS_STORAGE_KEY, JSON.stringify(prefs));
  } catch {
    // Storage can be unavailable (private window, quota); the backend copy still persists.
  }
}
