// Operations on character voices: apply, rename and delete (confirmed) for every voice but Clean,
// saving or reverting the active voice's edits, and restoring the factory voices (confirmed).
import { characterEntryLabel, characters, chain, preferences, type CharacterEntry } from "$lib/audio";
import { t } from "$lib/i18n/index.svelte";
import { confirmDialog, toast, type MenuItem } from "$lib/ui";
import { characterDialog } from "./character-dialog.svelte";

export function applyCharacter(entry: CharacterEntry): Promise<boolean> {
  return characters.apply(entry.id);
}

export async function deleteCharacter(entry: CharacterEntry): Promise<void> {
  const name = characterEntryLabel(entry);
  const confirmed = await confirmDialog({
    title: t("effects.characters.delete_title", { name }),
    message: t(entry.kind === "factory" ? "effects.characters.delete_builtin_message" : "effects.characters.delete_message"),
    confirmLabel: t("effects.characters.delete"),
    cancelLabel: t("common.cancel"),
    danger: true,
  });
  if (!confirmed || !(await characters.remove(entry.id))) return;
  if (preferences.isFavoriteCharacter(entry.id)) preferences.toggleFavoriteCharacter(entry.id);
  toast.ok(t("effects.characters.deleted", { name }));
}

/** Overwrites the active voice with the current effects (a built-in is saved over). */
export async function saveActiveCharacter(): Promise<void> {
  const active = chain.activeCharacter ? characters.find(chain.activeCharacter) : undefined;
  if (!active || !(await chain.saveActiveCharacter())) return;
  toast.ok(t("effects.characters.updated", { name: characterEntryLabel(active) }));
}

/** Drops the unsaved edits of the active voice. */
export async function revertActiveCharacter(): Promise<void> {
  const active = chain.activeCharacter ? characters.find(chain.activeCharacter) : undefined;
  if (!active || !(await characters.apply(active.id))) return;
  toast.ok(t("effects.characters.reverted", { name: characterEntryLabel(active) }));
}

export async function restoreFactoryCharacters(): Promise<void> {
  const confirmed = await confirmDialog({
    title: t("effects.characters.restore_title"),
    message: t("effects.characters.restore_message"),
    confirmLabel: t("effects.characters.restore_confirm"),
    cancelLabel: t("common.cancel"),
  });
  if (!confirmed || !(await characters.restoreFactory())) return;
  toast.ok(t("effects.characters.restored"));
}

/** Context menu of a voice: apply, rename, delete. */
export function characterMenuItems(entry: CharacterEntry): MenuItem[] {
  return [
    {
      id: "apply",
      label: t("effects.characters.apply"),
      icon: "check",
      disabled: chain.activeCharacter === entry.id && !chain.characterModified,
      onselect: () => void applyCharacter(entry),
    },
    { kind: "separator" },
    {
      id: "rename",
      label: t("effects.characters.rename"),
      icon: "pencil",
      onselect: () => characterDialog.openRename(entry),
    },
    { kind: "separator" },
    {
      id: "delete",
      label: t("effects.characters.delete"),
      icon: "trash",
      danger: true,
      onselect: () => void deleteCharacter(entry),
    },
  ];
}
