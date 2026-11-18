// State of the "Edit appearance" dialog (`AppearanceDialog`, mounted once in the shell): which
// voice, preset or sound it edits. Opened from the context menu of any card.
import type { CharacterEntry, PresetEntry, SoundInfo } from "$lib/audio";

export type AppearanceTarget =
  | { kind: "voice"; entry: CharacterEntry }
  | { kind: "preset"; entry: PresetEntry }
  | { kind: "sound"; sound: SoundInfo };

class AppearanceDialog {
  open = $state(false);
  target = $state.raw<AppearanceTarget | null>(null);

  show(target: AppearanceTarget): void {
    this.target = target;
    this.open = true;
  }
}

export const appearanceDialog = new AppearanceDialog();
