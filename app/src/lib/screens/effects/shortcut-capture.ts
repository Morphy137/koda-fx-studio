// Keyboard capture and formatting helpers for global FX shortcuts.
// Outputs accelerator strings compatible with both `fs-core-service` validation and
// `tauri-plugin-global-shortcut` (e.g. "Ctrl+Shift+F10", "Alt+F8").

const MODIFIER_KEYS = new Set(["Control", "Shift", "Alt", "Meta", "OS", "AltGraph"]);
const IGNORED_KEYS = new Set(["Dead", "Process", "Unidentified"]);

const CODE_TO_KEY: Record<string, string> = {
  Space: "Space",
  Tab: "Tab",
  Enter: "Enter",
  Backspace: "Backspace",
  Delete: "Delete",
  Insert: "Insert",
  Home: "Home",
  End: "End",
  PageUp: "PageUp",
  PageDown: "PageDown",
  ArrowUp: "ArrowUp",
  ArrowDown: "ArrowDown",
  ArrowLeft: "ArrowLeft",
  ArrowRight: "ArrowRight",
  Minus: "Minus",
  Equal: "Equal",
  BracketLeft: "BracketLeft",
  BracketRight: "BracketRight",
  Backslash: "Backslash",
  Semicolon: "Semicolon",
  Quote: "Quote",
  Backquote: "Backquote",
  Comma: "Comma",
  Period: "Period",
  Slash: "Slash",
  NumpadAdd: "NumpadAdd",
  NumpadSubtract: "NumpadSubtract",
  NumpadMultiply: "NumpadMultiply",
  NumpadDivide: "NumpadDivide",
  NumpadDecimal: "NumpadDecimal",
  NumpadEnter: "NumpadEnter",
  PrintScreen: "PrintScreen",
  ScrollLock: "ScrollLock",
  Pause: "Pause",
  CapsLock: "CapsLock",
  NumLock: "NumLock",
  MediaPlayPause: "MediaPlayPause",
  MediaStop: "MediaStop",
  MediaTrackNext: "MediaTrackNext",
  MediaTrackPrevious: "MediaTrackPrevious",
  AudioVolumeUp: "AudioVolumeUp",
  AudioVolumeDown: "AudioVolumeDown",
  AudioVolumeMute: "AudioVolumeMute",
};

/** Returns the modifiers currently held in canonical display order. */
export function liveModifiersFromEvent(event: KeyboardEvent): string[] {
  const mods: string[] = [];
  if (event.ctrlKey) mods.push("Ctrl");
  if (event.altKey) mods.push("Alt");
  if (event.shiftKey) mods.push("Shift");
  if (event.metaKey) mods.push("Super");
  return mods;
}

function keyTokenFromEvent(event: KeyboardEvent): string | null {
  if (MODIFIER_KEYS.has(event.key) || IGNORED_KEYS.has(event.key)) return null;

  const { code } = event;
  if (code in CODE_TO_KEY) return CODE_TO_KEY[code];

  const letterMatch = /^Key([A-Z])$/.exec(code);
  if (letterMatch) return letterMatch[1];

  const digitMatch = /^Digit([0-9])$/.exec(code);
  if (digitMatch) return digitMatch[1];

  const numpadMatch = /^Numpad([0-9])$/.exec(code);
  if (numpadMatch) return `Numpad${numpadMatch[1]}`;

  if (/^F([1-9]|1[0-9]|2[0-4])$/.test(code)) return code;

  if (event.key === " ") return "Space";
  if (event.key === "+") return "Plus";

  const trimmed = event.key.trim();
  if (!trimmed || /\s|\+/.test(trimmed)) return null;
  return trimmed.length === 1 ? trimmed.toUpperCase() : trimmed;
}

/** Converts a non-modifier keydown event into an accelerator string, or null if still waiting. */
export function acceleratorFromKeyEvent(event: KeyboardEvent): string | null {
  const key = keyTokenFromEvent(event);
  if (!key) return null;
  const parts = [...liveModifiersFromEvent(event), key];
  return parts.join("+");
}

/** What a keydown means while a shortcut is being recorded. */
export type CaptureOutcome =
  | { kind: "cancel"; /** True when the browser's default (moving focus) must still happen. */ passThrough: boolean }
  | { kind: "unbind" }
  | { kind: "commit"; accelerator: string }
  | { kind: "wait" };

/**
 * Interprets one keydown of a recording. Escape always cancels, even with modifiers held (so
 * Ctrl+Esc or Shift+Esc are never bound); Tab and Shift+Tab cancel and leave focus movement to
 * the browser instead of trapping it; Backspace/Delete alone unbinds; a modifier-only press waits.
 */
export function interpretCaptureKey(event: KeyboardEvent): CaptureOutcome {
  if (event.key === "Escape") return { kind: "cancel", passThrough: false };
  if (event.key === "Tab") return { kind: "cancel", passThrough: true };
  const hasModifiers = event.ctrlKey || event.altKey || event.shiftKey || event.metaKey;
  if (!hasModifiers && (event.key === "Backspace" || event.key === "Delete")) return { kind: "unbind" };
  const accelerator = acceleratorFromKeyEvent(event);
  return accelerator ? { kind: "commit", accelerator } : { kind: "wait" };
}

/** Splits a binding string such as "Ctrl+Shift+F10" into display tokens. */
export function splitShortcutTokens(binding: string | null): string[] {
  if (!binding) return [];
  return binding
    .split("+")
    .map((part) => part.trim())
    .filter((part) => part.length > 0);
}
