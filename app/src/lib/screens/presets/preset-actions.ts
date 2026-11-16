// The operations on presets shared by Home and Settings: apply, overwrite, export, delete (each
// confirmed where it destroys something), import, and the context menu that lists them.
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
    message: t("presets.delete_message"),
    confirmLabel: t("presets.delete"),
    cancelLabel: t("common.cancel"),
    danger: true,
  });
  if (confirmed && (await presets.remove(entry.id))) toast.ok(t("presets.deleted", { name }));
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
 * Context menu of a preset: every preset can be applied and given another look; user presets can
 * also be renamed, overwritten, exported and deleted.
 */
export function presetMenuItems(entry: PresetEntry): MenuItem[] {
  const items: MenuItem[] = [
    { id: "apply", label: t("presets.apply"), icon: "check", disabled: chain.preset === entry.id, onselect: () => void applyPreset(entry) },
    { id: "appearance", label: t("cards.edit.menu"), icon: "palette", onselect: () => appearanceDialog.show({ kind: "preset", entry }) },
  ];
  if (entry.kind !== "user") return items;
  return [
    ...items,
    { kind: "separator" },
    { id: "rename", label: t("presets.rename"), icon: "pencil", onselect: () => presetDialog.openRename(entry) },
    { id: "overwrite", label: t("presets.overwrite"), icon: "save", onselect: () => void overwritePreset(entry) },
    { id: "export", label: t("presets.export"), icon: "export", onselect: () => void exportPreset(entry) },
    { kind: "separator" },
    { id: "delete", label: t("presets.delete"), icon: "trash", danger: true, onselect: () => void deletePreset(entry) },
  ];
}
