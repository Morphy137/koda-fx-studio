// Preferences store: the opaque UI preferences (appearance, language, sidebar) and the behaviour
// switches (launch and close behaviour).
//
// UI preferences are mirrored in `localStorage` (synchronously, so the theme and language apply
// before the first paint, see `app.html`) and persisted in the backend with `ui_prefs_set`, which
// replaces the whole object: every write is a debounced read-modify-write that keeps keys other
// features may have stored. The backend copy wins at start-up. The `locale` key must stay current
// because the tray menu follows it.
import { audioApi, type UiPrefsObject } from "./api";
import { attempt, reportError } from "./errors";
import { DEFAULT_BEHAVIOR, type BehaviorPatch, type BehaviorSettings } from "./types";
import { getLocale, isLocale, setLocale, type Locale } from "$lib/i18n/index.svelte";
import { readStoredPrefs, writeStoredPrefs } from "$lib/i18n/stored-prefs";
import { onAppearanceChange, setAppearance, type Appearance } from "$lib/ui/theme.svelte";

/** Delay that merges a burst of changes (a theme click, a sidebar toggle) into one write. */
const PERSIST_DEBOUNCE_MS = 400;
const SIDEBAR_COLLAPSED_KEY = "sidebar_collapsed";
const LOCALE_KEY = "locale";
const FAVORITE_CHARACTERS_KEY = "favorite_characters";
const FAVORITE_PRESETS_KEY = "favorite_presets";
const FAVORITE_SOUNDS_KEY = "favorite_sounds";
const FAVORITE_EFFECTS_KEY = "favorite_effects";
const CARD_OVERRIDES_KEY = "card_overrides";
const DEVICE_SECTIONS_OPEN_KEY = "device_sections_open";

/** The kinds of card whose look can be customised; the overlay is keyed `<kind>:<id>`. */
export type CardKind = "voice" | "preset" | "sound";

/** A customised look: only the fields the user changed (name only for built-in items). */
export interface CardOverride {
  name?: string;
  colour?: string;
  icon?: string;
}

const OVERRIDE_FIELDS = ["name", "colour", "icon"] as const;
const OVERRIDE_KEY_PATTERN = /^(voice|preset|sound):./;

function cardKey(kind: CardKind, id: string): string {
  return `${kind}:${id}`;
}

function parseCardOverrides(value: unknown): Record<string, CardOverride> {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return {};
  const overrides: Record<string, CardOverride> = {};
  for (const [key, raw] of Object.entries(value)) {
    if (!OVERRIDE_KEY_PATTERN.test(key) || typeof raw !== "object" || raw === null) continue;
    const entry: CardOverride = {};
    for (const field of OVERRIDE_FIELDS) {
      const text = (raw as Record<string, unknown>)[field];
      if (typeof text === "string" && text.length > 0) entry[field] = text;
    }
    if (Object.keys(entry).length > 0) overrides[key] = entry;
  }
  return overrides;
}

function parseStringList(value: unknown): string[] {
  if (!Array.isArray(value)) return [];
  const seen = new Set<string>();
  const list: string[] = [];
  for (const entry of value) {
    if (typeof entry === "string" && entry.length > 0 && !seen.has(entry)) {
      seen.add(entry);
      list.push(entry);
    }
  }
  return list;
}

function toggleListEntry(list: readonly string[], id: string): string[] {
  return list.includes(id) ? list.filter((entry) => entry !== id) : [...list, id];
}

function appearanceFrom(prefs: UiPrefsObject): Partial<Appearance> {
  return {
    theme: prefs.theme as Appearance["theme"],
    accent: prefs.accent as Appearance["accent"],
    customAccent: prefs.customAccent as Appearance["customAccent"],
    motion: prefs.motion as Appearance["motion"],
  };
}

export class PreferencesStore {
  sidebarCollapsed = $state(false);
  behavior = $state<BehaviorSettings>({ ...DEFAULT_BEHAVIOR });
  favoriteCharacters = $state.raw<string[]>([]);
  favoritePresets = $state.raw<string[]>([]);
  favoriteSounds = $state.raw<string[]>([]);
  favoriteEffects = $state.raw<string[]>([]);
  /** Customised names, colours and icons of cards, by `<kind>:<id>`; see `cardOverride`. */
  cardOverrides = $state.raw<Record<string, CardOverride>>({});

  /** Ids of the Device screen sections left unfolded; every section starts folded. */
  deviceSectionsOpen = $state.raw<string[]>([]);

  #known: UiPrefsObject = readStoredPrefs();
  #pending: UiPrefsObject = {};
  #timer: ReturnType<typeof setTimeout> | undefined;
  #adopting = false;
  #started = false;

  constructor() {
    // Runs at module load, before any component renders, so the controls start in sync.
    this.#apply(this.#known);
    onAppearanceChange((appearance) => {
      if (!this.#adopting) this.#patch({ ...appearance });
    });
  }

  /** Loads the backend copies; the first launch pushes the browser-side values to the backend. */
  async init(): Promise<void> {
    if (!this.#started) {
      this.#started = true;
      document.addEventListener("visibilitychange", this.#flushWhenHidden);
    }
    const [prefs, behavior] = await Promise.all([
      attempt(() => audioApi.uiPrefsGet()),
      attempt(() => audioApi.behaviorGet()),
    ]);
    if (behavior.ok) this.behavior = { ...DEFAULT_BEHAVIOR, ...behavior.value };
    if (!prefs.ok) return;
    if (Object.keys(prefs.value).length === 0) {
      this.#patch({ ...this.#known, [LOCALE_KEY]: getLocale() });
      return;
    }
    this.#known = { ...prefs.value };
    writeStoredPrefs(this.#known);
    this.#apply(this.#known);
    // The tray follows the stored language, so it must exist even if it was never changed.
    if (!isLocale(this.#known[LOCALE_KEY])) this.#patch({ [LOCALE_KEY]: getLocale() });
  }

  dispose(): void {
    document.removeEventListener("visibilitychange", this.#flushWhenHidden);
    this.#started = false;
    void this.flush();
  }

  /** Changes the language, persists it and keeps the tray's `locale` key current. */
  setLanguage(locale: Locale): void {
    setLocale(locale);
    this.#patch({ [LOCALE_KEY]: locale });
  }

  setSidebarCollapsed(collapsed: boolean): void {
    this.sidebarCollapsed = collapsed;
    this.#patch({ [SIDEBAR_COLLAPSED_KEY]: collapsed });
  }

  isDeviceSectionOpen(id: string): boolean {
    return this.deviceSectionsOpen.includes(id);
  }

  setDeviceSectionOpen(id: string, open: boolean): void {
    if (this.isDeviceSectionOpen(id) === open) return;
    const next = open ? [...this.deviceSectionsOpen, id] : this.deviceSectionsOpen.filter((entry) => entry !== id);
    this.deviceSectionsOpen = next;
    this.#patch({ [DEVICE_SECTIONS_OPEN_KEY]: next });
  }

  isFavoriteCharacter(id: string): boolean {
    return this.favoriteCharacters.includes(id);
  }

  toggleFavoriteCharacter(id: string): void {
    const next = toggleListEntry(this.favoriteCharacters, id);
    this.favoriteCharacters = next;
    this.#patch({ [FAVORITE_CHARACTERS_KEY]: next });
  }

  isFavoritePreset(id: string): boolean {
    return this.favoritePresets.includes(id);
  }

  toggleFavoritePreset(id: string): void {
    const next = toggleListEntry(this.favoritePresets, id);
    this.favoritePresets = next;
    this.#patch({ [FAVORITE_PRESETS_KEY]: next });
  }

  isFavoriteSound(id: string): boolean {
    return this.favoriteSounds.includes(id);
  }

  toggleFavoriteSound(id: string): void {
    const next = toggleListEntry(this.favoriteSounds, id);
    this.favoriteSounds = next;
    this.#patch({ [FAVORITE_SOUNDS_KEY]: next });
  }

  isFavoriteEffect(id: string): boolean {
    return this.favoriteEffects.includes(id);
  }

  toggleFavoriteEffect(id: string): void {
    const next = toggleListEntry(this.favoriteEffects, id);
    this.favoriteEffects = next;
    this.#patch({ [FAVORITE_EFFECTS_KEY]: next });
  }

  /** The customised look of a card, or undefined while it has the default one. */
  cardOverride(kind: CardKind, id: string): CardOverride | undefined {
    return this.cardOverrides[cardKey(kind, id)];
  }

  /** Merges `patch` into a card's look; a field set to undefined goes back to its default. */
  setCardOverride(kind: CardKind, id: string, patch: { [field in keyof CardOverride]: string | undefined }): void {
    const merged: CardOverride = { ...this.cardOverride(kind, id) };
    for (const field of OVERRIDE_FIELDS) {
      if (!(field in patch)) continue;
      const value = patch[field];
      if (value) merged[field] = value;
      else delete merged[field];
    }
    this.#writeCardOverride(cardKey(kind, id), merged);
  }

  /** Puts a card back to its default look. */
  resetCardOverride(kind: CardKind, id: string): void {
    this.#writeCardOverride(cardKey(kind, id), {});
  }

  /** A renamed item keeps its look (and its favourite star) under its new id. */
  renameCard(kind: CardKind, from: string, to: string): void {
    if (from === to) return;
    const existing = this.cardOverride(kind, from);
    if (existing) {
      this.#writeCardOverride(cardKey(kind, from), {});
      this.#writeCardOverride(cardKey(kind, to), existing);
    }
    if (kind === "voice" && this.isFavoriteCharacter(from)) {
      this.favoriteCharacters = this.favoriteCharacters.map((id) => (id === from ? to : id));
      this.#patch({ [FAVORITE_CHARACTERS_KEY]: this.favoriteCharacters });
    }
    if (kind === "preset" && this.isFavoritePreset(from)) {
      this.favoritePresets = this.favoritePresets.map((id) => (id === from ? to : id));
      this.#patch({ [FAVORITE_PRESETS_KEY]: this.favoritePresets });
    }
    if (kind === "sound" && this.isFavoriteSound(from)) {
      this.favoriteSounds = this.favoriteSounds.map((id) => (id === from ? to : id));
      this.#patch({ [FAVORITE_SOUNDS_KEY]: this.favoriteSounds });
    }
  }

  /** A deleted item leaves no look and no favourite star behind. */
  forgetCard(kind: CardKind, id: string): void {
    this.#writeCardOverride(cardKey(kind, id), {});
    if (kind === "voice" && this.isFavoriteCharacter(id)) this.toggleFavoriteCharacter(id);
    if (kind === "preset" && this.isFavoritePreset(id)) this.toggleFavoritePreset(id);
    if (kind === "sound" && this.isFavoriteSound(id)) this.toggleFavoriteSound(id);
  }

  /** Drops the customised look of every built-in card of `kind` (user items have `user:` ids). */
  resetBuiltInCards(kind: CardKind): void {
    for (const key of Object.keys(this.cardOverrides)) {
      const id = key.slice(kind.length + 1);
      if (key.startsWith(`${kind}:`) && !id.startsWith("user:")) this.#writeCardOverride(key, {});
    }
  }

  /** Optimistic update of a behaviour switch; reverts if the backend refuses. */
  async updateBehavior(patch: BehaviorPatch): Promise<void> {
    const previous = this.behavior;
    this.behavior = { ...previous, ...patch };
    const result = await attempt(() => audioApi.behaviorUpdate(patch));
    if (result.ok) {
      this.behavior = { ...DEFAULT_BEHAVIOR, ...result.value };
      return;
    }
    this.behavior = previous;
    reportError(result.error);
  }

  /** Writes pending preferences to the backend now. */
  async flush(): Promise<void> {
    clearTimeout(this.#timer);
    this.#timer = undefined;
    const pending = this.#pending;
    if (Object.keys(pending).length === 0) return;
    this.#pending = {};
    const latest = await attempt(() => audioApi.uiPrefsGet());
    const merged = { ...(latest.ok ? latest.value : {}), ...pending };
    const stored = await attempt(() => audioApi.uiPrefsSet(merged));
    if (!stored.ok) reportError(stored.error);
  }

  #writeCardOverride(key: string, entry: CardOverride): void {
    const next = { ...this.cardOverrides };
    if (Object.keys(entry).length > 0) next[key] = entry;
    else if (key in next) delete next[key];
    else return;
    this.cardOverrides = next;
    this.#patch({ [CARD_OVERRIDES_KEY]: next });
  }

  #apply(prefs: UiPrefsObject): void {
    this.#adopting = true;
    try {
      // Saved preferences are adopted, not chosen: no cross-fade (it would flash at start-up).
      setAppearance(appearanceFrom(prefs), { fade: false });
      if (isLocale(prefs[LOCALE_KEY])) setLocale(prefs[LOCALE_KEY]);
      this.sidebarCollapsed = prefs[SIDEBAR_COLLAPSED_KEY] === true;
      this.favoriteCharacters = parseStringList(prefs[FAVORITE_CHARACTERS_KEY]);
      this.favoritePresets = parseStringList(prefs[FAVORITE_PRESETS_KEY]);
      this.favoriteSounds = parseStringList(prefs[FAVORITE_SOUNDS_KEY]);
      this.favoriteEffects = parseStringList(prefs[FAVORITE_EFFECTS_KEY]);
      this.cardOverrides = parseCardOverrides(prefs[CARD_OVERRIDES_KEY]);
      this.deviceSectionsOpen = parseStringList(prefs[DEVICE_SECTIONS_OPEN_KEY]);
    } finally {
      this.#adopting = false;
    }
  }

  #patch(partial: UiPrefsObject): void {
    this.#known = { ...this.#known, ...partial };
    this.#pending = { ...this.#pending, ...partial };
    writeStoredPrefs(this.#known);
    clearTimeout(this.#timer);
    this.#timer = setTimeout(() => void this.flush(), PERSIST_DEBOUNCE_MS);
  }

  #flushWhenHidden = (): void => {
    if (document.visibilityState === "hidden") void this.flush();
  };
}

export const preferences = new PreferencesStore();
