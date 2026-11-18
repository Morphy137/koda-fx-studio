// The order the pads are shown in, and how a change of that order reaches the backend. Favourites
// are listed first; inside each group the order is the library's. The backend only knows the
// library order, so moving a pad permutes the slots its group already occupies there: the pads
// of the other group stay where they are, and a pad that loses its star returns to its own place.
import { preferences, soundboard, type SoundInfo } from "$lib/audio";

export type PadGroup = "favourite" | "other";

export function padGroup(id: string): PadGroup {
  return preferences.isFavoriteSound(id) ? "favourite" : "other";
}

/** The pads as shown: favourites first, then the rest, each in library order. */
export function displayedSounds(): SoundInfo[] {
  const sounds = soundboard.sounds;
  return [
    ...sounds.filter((sound) => padGroup(sound.id) === "favourite"),
    ...sounds.filter((sound) => padGroup(sound.id) === "other"),
  ];
}

/** Puts the ids of one group, in `shown` order, into the slots that group has in `library`. */
function fillGroupSlots(library: string[], shown: string[], group: PadGroup): string[] {
  const queue = shown.filter((id) => padGroup(id) === group);
  return library.map((id) => (padGroup(id) === group ? (queue.shift() ?? id) : id));
}

/** Applies a new displayed order (every id once), as a drag or a keyboard move produced it. */
export function reorderDisplayed(shown: string[]): Promise<void> {
  const library = soundboard.sounds.map((sound) => sound.id);
  const next = fillGroupSlots(fillGroupSlots(library, shown, "favourite"), shown, "other");
  return soundboard.reorder(next);
}

/** The displayed index `offset` places from the pad, or -1 when that is outside the pad's group. */
export function neighbourIndex(id: string, offset: number): number {
  const shown = displayedSounds().map((sound) => sound.id);
  const target = shown.indexOf(id) + offset;
  if (target < 0 || target >= shown.length || padGroup(shown[target]) !== padGroup(id)) return -1;
  return target;
}

/** Moves a pad `offset` places inside its group (the keyboard alternative to dragging). */
export async function moveSound(id: string, offset: number): Promise<void> {
  const target = neighbourIndex(id, offset);
  if (target < 0) return;
  const shown = displayedSounds().map((sound) => sound.id);
  shown.splice(target, 0, ...shown.splice(shown.indexOf(id), 1));
  await reorderDisplayed(shown);
}
