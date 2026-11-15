// Operations on user character voices: apply, rename and delete (confirmed), and the context menu
// that lists them. Factory characters can only be applied.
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
    message: t("effects.characters.delete_message"),
    confirmLabel: t("effects.characters.delete"),
    cancelLabel: t("common.cancel"),
    danger: true,
  });
  if (!confirmed || !(await characters.remove(entry.id))) return;
  if (preferences.isFavoriteCharacter(entry.id)) preferences.toggleFavoriteCharacter(entry.id);
  toast.ok(t("effects.characters.deleted", { name }));
}

/** Context menu of a user character: apply, rename, delete. */
export function characterMenuItems(entry: CharacterEntry): MenuItem[] {
  return [
    {
      id: "apply",
      label: t("effects.characters.apply"),
      icon: "check",
      disabled: chain.activeCharacter === entry.id,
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
