// The one resolver for how a voice, a chain preset or a sound looks as a card: its name, colour
// and icon. The built-in look comes from the visuals tables of each screen; the user's changes
// ("Edit appearance") are an overlay in the UI preferences, so every place that draws these items
// goes through here and shows the customised look.
import {
  SOUND_COLOURS,
  characterEntryLabel,
  characters,
  defaultEntryLabel,
  preferences,
  presetEntryLabel,
  presets,
  type CardKind,
  type CharacterEntry,
  type PresetEntry,
  type SoundInfo,
} from "$lib/audio";
import { t } from "$lib/i18n/index.svelte";
import { ICON_NAMES, type Hue, type IconChoice, type IconName } from "$lib/ui";
import { characterEntryVisual } from "../effects/character-visuals";
import { presetVisual } from "../presets/preset-visuals";
import { MODE_ICONS, soundHue } from "../soundboard/sound-visuals";

export interface CardLook {
  name: string;
  hue: Hue;
  icon: IconName;
}

/** The colours a card can be given: the sound colours, which the backend already stores. */
export const CARD_COLOURS: readonly Hue[] = SOUND_COLOURS;

/** The icons offered by the appearance dialog: the existing set, without the UI-only glyphs. */
export const CARD_ICONS: readonly IconName[] = [
  "microphone",
  "headphones",
  "volume",
  "waveform",
  "spectrum",
  "equalizer",
  "faders",
  "sliders",
  "saturation",
  "compressor",
  "wand",
  "pads",
  "play",
  "refresh",
  "record",
  "music",
  "bell",
  "bolt",
  "flame",
  "rocket",
  "heart",
  "star",
  "smile",
  "cloud",
  "sun",
  "moon",
  "gear",
  "palette",
  "globe",
  "power",
  "clock",
  "keyboard",
  "pin",
  "char-high",
  "char-deep",
  "char-chipmunk",
  "char-giant",
  "char-demon",
  "char-alien",
  "char-ghost",
  "char-robot",
  "char-child",
  "char-elder",
  "char-radio",
  "char-megaphone",
  "char-synth",
  "char-tuned",
];

function customHue(kind: CardKind, id: string): Hue | undefined {
  const colour = preferences.cardOverride(kind, id)?.colour;
  return CARD_COLOURS.find((hue) => hue === colour);
}

function customIcon(kind: CardKind, id: string): IconName | undefined {
  const icon = preferences.cardOverride(kind, id)?.icon;
  return ICON_NAMES.find((name) => name === icon);
}

/** The built-in look of a voice (the colour rotation of a user voice follows its list position). */
export function defaultVoiceLook(entry: CharacterEntry): CardLook {
  const { icon, hue } = characterEntryVisual(entry, characters.user.findIndex((user) => user.id === entry.id));
  return { name: entry.kind === "factory" ? defaultEntryLabel("voice", entry.id) : characterEntryLabel(entry), hue, icon };
}

export function voiceLook(entry: CharacterEntry): CardLook {
  const base = defaultVoiceLook(entry);
  return {
    name: characterEntryLabel(entry),
    hue: customHue("voice", entry.id) ?? base.hue,
    icon: customIcon("voice", entry.id) ?? base.icon,
  };
}

export function defaultPresetLook(entry: PresetEntry): CardLook {
  const { icon, hue } = presetVisual(entry, presets.user.findIndex((user) => user.id === entry.id));
  return { name: entry.kind === "factory" ? defaultEntryLabel("preset", entry.id) : presetEntryLabel(entry), hue, icon };
}

export function presetLook(entry: PresetEntry): CardLook {
  const base = defaultPresetLook(entry);
  return {
    name: presetEntryLabel(entry),
    hue: customHue("preset", entry.id) ?? base.hue,
    icon: customIcon("preset", entry.id) ?? base.icon,
  };
}

/** A sound's default icon says how it plays; its colour and name live in the backend. */
export function defaultSoundLook(sound: SoundInfo): CardLook {
  return { name: sound.name, hue: soundHue(sound), icon: MODE_ICONS[sound.mode] };
}

export function soundLook(sound: SoundInfo): CardLook {
  const base = defaultSoundLook(sound);
  return { ...base, icon: customIcon("sound", sound.id) ?? base.icon };
}

/** The icons of the picker, with `current` added when it is not one of the curated ones. */
export function iconChoices(current: IconName): IconChoice[] {
  const names = CARD_ICONS.includes(current) ? CARD_ICONS : [current, ...CARD_ICONS];
  return names.map((value) => ({ value, label: t(`cards.icon.${value}`) }));
}
