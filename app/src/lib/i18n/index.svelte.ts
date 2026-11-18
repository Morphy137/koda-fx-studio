// Minimal, dependency-free i18n. Keys are dot-separated semantic paths (e.g. "app.title").
import en from "./locales/en.json";
import es from "./locales/es.json";
import { readStoredPrefs } from "./stored-prefs";

export const LOCALES = { en, es } as const;
export type Locale = keyof typeof LOCALES;
export const DEFAULT_LOCALE: Locale = "en";

type Dictionary = { [key: string]: string | Dictionary };

let current = $state<Locale>(detectLocale());

export function isLocale(value: unknown): value is Locale {
  return typeof value === "string" && value in LOCALES;
}

/** The stored language, else the browser's, else English. */
function detectLocale(): Locale {
  if (typeof localStorage === "undefined") return DEFAULT_LOCALE;
  const stored = readStoredPrefs().locale;
  if (isLocale(stored)) return stored;
  const language = navigator.language.slice(0, 2);
  return isLocale(language) ? language : DEFAULT_LOCALE;
}

function lookup(dictionary: Dictionary, key: string): string | undefined {
  let node: string | Dictionary | undefined = dictionary;
  for (const part of key.split(".")) {
    if (typeof node !== "object") return undefined;
    node = node[part];
  }
  return typeof node === "string" ? node : undefined;
}

export function getLocale(): Locale {
  return current;
}

export function setLocale(locale: Locale): void {
  current = locale;
  if (typeof document !== "undefined") document.documentElement.lang = locale;
}

/** Translates `key`, falling back to English and finally to the key itself. */
export function t(key: string, params: Record<string, string | number> = {}): string {
  const template =
    lookup(LOCALES[current], key) ?? lookup(LOCALES[DEFAULT_LOCALE], key) ?? key;
  return template.replace(/\{(\w+)\}/g, (match, name) =>
    name in params ? String(params[name]) : match,
  );
}
