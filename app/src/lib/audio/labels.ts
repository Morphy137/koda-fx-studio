// Localised labels for open-ended backend values, with graceful fallbacks.
import { t } from "$lib/i18n/index.svelte";
import type { AudioEvent, ServiceError } from "./types";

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
