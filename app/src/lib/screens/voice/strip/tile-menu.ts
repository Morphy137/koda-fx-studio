// The context menu of a chain tile: switch on/off, reset to defaults, open its guide, move along the
// visible chain and remove it.
import { chain, moduleLabel } from "$lib/audio";
import { t } from "$lib/i18n/index.svelte";
import type { MenuItem } from "$lib/ui";
import { moveModule, removeModule, resetModule, switchModule } from "../module-actions";
import { moduleInfo } from "../ModuleInfoModal.svelte";
import { isFixedModule, isRemovableModule } from "../modules";
import { selection } from "../selection.svelte";
import { visibleOrder } from "../visible-modules.svelte";

export function tileMenuItems(moduleId: string): MenuItem[] {
  const enabled = chain.moduleEnabled(moduleId);
  const items: MenuItem[] = [{ kind: "heading", label: moduleLabel(moduleId) }];
  if (enabled !== null) {
    items.push({
      id: "toggle",
      label: enabled ? t("voice.menu.disable") : t("voice.menu.enable"),
      icon: "power",
      onselect: () => switchModule(moduleId, !enabled),
    });
  }
  items.push(
    { id: "reset", label: t("voice.menu.reset"), icon: "refresh", onselect: () => resetModule(moduleId) },
    {
      id: "info",
      label: t("voice.menu.info"),
      icon: "info",
      onselect: () => {
        selection.select(moduleId);
        moduleInfo.show(moduleId);
      },
    },
  );
  if (isFixedModule(moduleId)) return items;
  const visible = visibleOrder();
  const index = visible.indexOf(moduleId);
  return [
    ...items,
    { kind: "separator" },
    {
      id: "left",
      label: t("voice.menu.move_left"),
      icon: "arrow-left",
      disabled: index <= 0,
      onselect: () => moveModule(moduleId, -1),
    },
    {
      id: "right",
      label: t("voice.menu.move_right"),
      icon: "arrow-right",
      disabled: index < 0 || index >= visible.length - 1,
      onselect: () => moveModule(moduleId, 1),
    },
    ...(isRemovableModule(moduleId)
      ? ([
          { kind: "separator" },
          {
            id: "remove",
            label: t("voice.menu.remove"),
            icon: "trash",
            onselect: () => removeModule(moduleId),
          },
        ] satisfies MenuItem[])
      : []),
  ];
}
