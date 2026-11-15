// How a sound looks: its hue, its mode icon and the time formats of the soundboard screen.
import { SOUND_COLOURS, type SoundColour, type SoundInfo, type SoundMode } from "$lib/audio";
import { t } from "$lib/i18n/index.svelte";
import type { Hue, IconName } from "$lib/ui";

const DEFAULT_COLOUR: SoundColour = "accent";
const MS_PER_SECOND = 1000;
const SECONDS_DECIMALS = 2;
const SHORT_SECONDS_DECIMALS = 1;

/** Whether pressing the pad does something: the sound is in memory, loads on demand or is loading. */
export function isPressable(sound: Pick<SoundInfo, "state">): boolean {
  return sound.state === "ready" || sound.state === "on_demand" || sound.state === "preparing";
}

/** Whether the length of the sound is known, so that it can be trimmed. */
export function isTrimmable(sound: Pick<SoundInfo, "state" | "duration_ms">): boolean {
  return isPressable(sound) && sound.duration_ms !== null;
}

export const MODE_ICONS: Record<SoundMode, IconName> = {
  one_shot: "play",
  loop: "refresh",
  toggle: "power",
};

/** The hue of a sound's colour; an unknown colour falls back to the accent. */
export function soundHue(sound: Pick<SoundInfo, "colour">): Hue {
  return (SOUND_COLOURS as readonly string[]).includes(sound.colour) ? (sound.colour as SoundColour) : DEFAULT_COLOUR;
}

export function modeLabel(mode: SoundMode): string {
  return t(`soundboard.mode.${mode}`);
}

export function colourLabel(colour: SoundColour): string {
  return t(`soundboard.colour.${colour}`);
}

/** Milliseconds as seconds with two decimals, the unit of the trim fields. */
export function msToSeconds(ms: number): number {
  return Number((ms / MS_PER_SECOND).toFixed(SECONDS_DECIMALS));
}

export function secondsToMs(seconds: number): number {
  return Math.round(seconds * MS_PER_SECOND);
}

/** "3.4 s" for a pad's length line. */
export function formatDuration(ms: number): string {
  return t("soundboard.pad.seconds", { value: (ms / MS_PER_SECOND).toFixed(SHORT_SECONDS_DECIMALS) });
}

/** The length of what plays: the trim window of a sound, or null while its length is unknown. */
export function playedLengthMs(sound: SoundInfo): number | null {
  if (sound.duration_ms === null) return null;
  return Math.max(0, (sound.trim_end_ms ?? sound.duration_ms) - sound.trim_start_ms);
}
