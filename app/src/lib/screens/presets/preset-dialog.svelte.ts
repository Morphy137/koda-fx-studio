// State of the "name a preset" dialog, which is mounted once in the shell (`PresetNameModal`) and
// opened from anywhere: the Home "save current as" tile, the preset context menus, Settings.
import type { PresetEntry } from "$lib/audio";

export type PresetDialogMode = "save" | "rename";

class PresetDialog {
  open = $state(false);
  mode = $state<PresetDialogMode>("save");
  /** The preset being renamed (null when saving a new one). */
  target = $state.raw<PresetEntry | null>(null);

  openSave(): void {
    this.mode = "save";
    this.target = null;
    this.open = true;
  }

  openRename(entry: PresetEntry): void {
    this.mode = "rename";
    this.target = entry;
    this.open = true;
  }
}

export const presetDialog = new PresetDialog();
