// State of the "name a character voice" dialog (`CharacterNameModal`), opened from the grid's save
// tile, the Custom-state save button and the context menu of a user card.
import type { CharacterEntry } from "$lib/audio";

export type CharacterDialogMode = "save" | "rename";

class CharacterDialog {
  open = $state(false);
  mode = $state<CharacterDialogMode>("save");
  /** The character being renamed (null when saving a new one). */
  target = $state.raw<CharacterEntry | null>(null);

  openSave(): void {
    this.mode = "save";
    this.target = null;
    this.open = true;
  }

  openRename(entry: CharacterEntry): void {
    this.mode = "rename";
    this.target = entry;
    this.open = true;
  }
}

export const characterDialog = new CharacterDialog();
