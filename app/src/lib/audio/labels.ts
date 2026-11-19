// Localised labels for open-ended backend values, with graceful fallbacks.
import { t } from "$lib/i18n/index.svelte";
import { formatNumber, type ParamDescriptor } from "./params";
import { preferences } from "./prefs.svelte";
import type {
  AppNotice,
  AudioEvent,
  CharacterEntry,
  PresetEntry,
  ReconnectReason,
  ServiceError,
  ShortcutAction,
} from "./types";

/** Translates `key`, or `fallbackKey` when `key` has no translation. */
function translateOr(key: string, fallbackKey: string, params: Record<string, string | number> = {}) {
  const text = t(key, params);
  return text === key ? t(fallbackKey, params) : text;
}

export function engineStateLabel(state: string): string {
  return translateOr(`audio.engine.state.${state}`, "audio.engine.state.unknown");
}

export function cableModeLabel(mode: string): string {
  return translateOr(`audio.cable.mode.${mode}`, "audio.cable.mode.unknown");
}

export function errorLabel(error: ServiceError): string {
  return translateOr(`audio.error.${error.code.replace(/^audio\./, "")}`, "audio.error.generic", {
    message: error.message,
  });
}

export function eventLabel(event: AudioEvent): string {
  return translateOr(`audio.event.${event.type}`, "audio.event.unknown", { type: event.type });
}

/** Translates the first key that has a translation, else returns `fallback`. */
function translateFirst(keys: string[], fallback: string): string {
  for (const key of keys) {
    const text = t(key);
    if (text !== key) return text;
  }
  return fallback;
}

export function moduleLabel(moduleId: string): string {
  return translateFirst([`audio.module.${moduleId}`], moduleId);
}

/** Label of a parameter: its own key, then the module-wide key (equaliser bands), then its id. */
export function paramLabel(descriptor: ParamDescriptor): string {
  return translateFirst(
    [`audio.param.${descriptor.id}`, `audio.param.${descriptor.module}.${descriptor.name}`],
    descriptor.id,
  );
}

export function optionLabel(descriptor: ParamDescriptor, option: string): string {
  return translateFirst(
    [`audio.option.${descriptor.module}.${descriptor.name}.${option}`],
    option,
  );
}

export function presetLabel(presetId: string): string {
  return translateFirst([`audio.preset.${presetId}`], presetId);
}

/** Short description of a preset, or null when it has none. */
export function presetHint(presetId: string): string | null {
  const key = `audio.preset_hint.${presetId}`;
  const text = t(key);
  return text === key ? null : text;
}

/**
 * Display name of a preset entry: a built-in preset has the name the user gave it (renamed in the
 * backend, or an older one kept in the appearance overlay) or else its localised name; a user
 * preset has its own name.
 */
export function presetEntryLabel(entry: PresetEntry): string {
  if (entry.kind !== "factory") return entry.name ?? entry.id;
  return entry.name ?? preferences.cardOverride("preset", entry.id)?.name ?? presetLabel(entry.id);
}

export function characterLabel(characterId: string): string {
  return translateFirst([`audio.character.${characterId}`], characterId);
}

/**
 * Display name of a character entry: a built-in voice has the name the user gave it in "Edit
 * appearance", else the one it was renamed to, else its localised name; a user voice has its own.
 */
export function characterEntryLabel(entry: CharacterEntry): string {
  if (entry.kind !== "factory") return entry.name ?? entry.id;
  return preferences.cardOverride("voice", entry.id)?.name ?? entry.name ?? characterLabel(entry.id);
}

/** The localised built-in name of a preset or voice, ignoring any customisation. */
export function defaultEntryLabel(kind: "preset" | "voice", id: string): string {
  return kind === "preset" ? presetLabel(id) : characterLabel(id);
}

/** Short description of a voice character, or null when it has none. */
export function characterHint(characterId: string): string | null {
  const key = `audio.character_hint.${characterId}`;
  const text = t(key);
  return text === key ? null : text;
}

/** One-line description of an effect module for the "Add effect" list, or null when it has none. */
export function moduleDescription(moduleId: string): string | null {
  for (const key of [`effects.modules.catalog.${moduleId}`, `fx.${moduleId.replace(/^fx_/, "")}.description`]) {
    const text = t(key);
    if (text !== key) return text;
  }
  return null;
}

export function shortcutActionLabel(action: ShortcutAction | (string & {})): string {
  return translateFirst([`effects.shortcuts.actions.${action}`], action);
}

/** Short description of a core shortcut action, or null when none is defined. */
export function shortcutActionDescription(action: ShortcutAction | (string & {})): string | null {
  const key = `effects.shortcuts.action_hints.${action}`;
  const text = t(key);
  return text === key ? null : text;
}

/** Message of a backend notice (`audio.notice.<code>`), followed by the failure behind it if any. */
export function noticeLabel(notice: AppNotice): string {
  const base = translateOr(`audio.notice.${notice.code}`, "audio.notice.unknown");
  return notice.error ? `${base} ${errorLabel(notice.error)}` : base;
}

export function reconnectReasonLabel(reason: ReconnectReason): string {
  return translateOr(`audio.reconnect.${reason.kind}`, "audio.reconnect.unknown");
}

export function streamRoleLabel(role: string): string {
  return translateFirst([`audio.stream.${role}`], role);
}

/** A float value with its unit, e.g. "-18.0 dB" or "3.0:1". */
export function formatParamValue(descriptor: ParamDescriptor, value: number): string {
  const number = formatNumber(descriptor, value);
  const key = `audio.unit.${descriptor.unit}`;
  const text = t(key, { value: number });
  return text === key ? t("audio.unit.none", { value: number }) : text;
}
