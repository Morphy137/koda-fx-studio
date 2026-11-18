// The operations on presets shared by Home, Voice and Settings: apply, save or revert the active
// preset's edits, overwrite, export, delete (each confirmed where it destroys something), import,
// restoring the factory presets, and the context menu that lists them.
import { chain, presetEntryLabel, presets, type PresetEntry } from "$lib/audio";
import { t } from "$lib/i18n/index.svelte";
import { confirmDialog, toast, type MenuItem } from "$lib/ui";
import { appearanceDialog } from "../cards/appearance-dialog.svelte";
import { presetDialog } from "./preset-dialog.svelte";

export function applyPreset(entry: PresetEntry): Promise<boolean> {
  return presets.apply(entry.id);
}

export async function overwritePreset(entry: PresetEntry): Promise<void> {
  const name = presetEntryLabel(entry);
  const confirmed = await confirmDialog({
    title: t("presets.overwrite_title", { name }),
    message: t("presets.overwrite_message"),
    confirmLabel: t("presets.overwrite"),
    cancelLabel: t("common.cancel"),
  });
  if (confirmed && (await presets.overwrite(entry.id))) toast.ok(t("presets.overwritten", { name }));
}

export async function deletePreset(entry: PresetEntry): Promise<void> {
  const name = presetEntryLabel(entry);
  const confirmed = await confirmDialog({
    title: t("presets.delete_title", { name }),
    message: t(entry.kind === "factory" ? "presets.delete_builtin_message" : "presets.delete_message"),
    confirmLabel: t("presets.delete"),
    cancelLabel: t("common.cancel"),
    danger: true,
  });
  if (confirmed && (await presets.remove(entry.id))) toast.ok(t("presets.deleted", { name }));
}

/** Saves the active preset's edits over it (a built-in is saved as an override). */
export async function saveActivePreset(): Promise<void> {
  const active = chain.preset ? presets.find(chain.preset) : undefined;
  if (!active || !(await presets.overwrite(active.id))) return;
  toast.ok(t("presets.updated", { name: presetEntryLabel(active) }));
}

/** Drops the unsaved edits of the active preset. */
export async function revertActivePreset(): Promise<void> {
  const active = chain.preset ? presets.find(chain.preset) : undefined;
  if (!active || !(await presets.apply(active.id))) return;
  toast.ok(t("presets.reverted", { name: presetEntryLabel(active) }));
}

export async function restoreFactoryPresets(): Promise<void> {
  const confirmed = await confirmDialog({
    title: t("presets.restore_title"),
    message: t("presets.restore_message"),
    confirmLabel: t("presets.restore_confirm"),
    cancelLabel: t("common.cancel"),
  });
  if (!confirmed || !(await presets.restoreFactory())) return;
  toast.ok(t("presets.restored"));
}

export async function exportPreset(entry: PresetEntry): Promise<void> {
  const path = await presets.export(entry.id);
  if (path) toast.ok(t("presets.exported", { path }));
}

/** Imports a preset file; the toast offers to apply it, because importing never does. */
export async function importPreset(): Promise<void> {
  const entry = await presets.import();
  if (!entry) return;
  const name = presetEntryLabel(entry);
  toast.ok(t("presets.imported", { name }), {
    action: { label: t("presets.apply"), onclick: () => void presets.apply(entry.id) },
  });
}

/**
 * Context menu of a preset: apply (which also reverts unsaved edits of the active one), edit
 * appearance, rename, overwrite with the current voice, export and delete. Built-in presets can do
 * all of it: deleting one hides it until the factory presets are restored.
 */
export function presetMenuItems(entry: PresetEntry): MenuItem[] {
  const active = chain.preset === entry.id;
  return [
    {
      id: "apply",
      label: t("presets.apply"),
      icon: "check",
      disabled: active && !chain.presetModified,
      onselect: () => void applyPreset(entry),
    },
    { id: "appearance", label: t("cards.edit.menu"), icon: "palette", onselect: () => appearanceDialog.show({ kind: "preset", entry }) },
    { kind: "separator" },
    { id: "rename", label: t("presets.rename"), icon: "pencil", onselect: () => presetDialog.openRename(entry) },
    { id: "overwrite", label: t("presets.overwrite"), icon: "save", onselect: () => void overwritePreset(entry) },
    { id: "export", label: t("presets.export"), icon: "export", onselect: () => void exportPreset(entry) },
    { kind: "separator" },
    { id: "delete", label: t("presets.delete"), icon: "trash", danger: true, onselect: () => void deletePreset(entry) },
  ];
}
