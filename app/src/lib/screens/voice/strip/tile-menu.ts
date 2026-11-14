// The context menu of a chain tile: switch on/off, reset to defaults, move along the chain.
import { chain, moduleLabel } from "$lib/audio";
import { t } from "$lib/i18n/index.svelte";
import type { MenuItem } from "$lib/ui";
import { moveModule, resetModule } from "../module-actions";
import { isFixedModule } from "../modules";

export function tileMenuItems(moduleId: string): MenuItem[] {
  const enabled = chain.moduleEnabled(moduleId);
  const items: MenuItem[] = [{ kind: "heading", label: moduleLabel(moduleId) }];
  if (enabled !== null) {
    items.push({
      id: "toggle",
      label: enabled ? t("voice.menu.disable") : t("voice.menu.enable"),
      icon: "power",
      onselect: () => chain.setModuleEnabled(moduleId, !enabled),
    });
  }
  items.push({ id: "reset", label: t("voice.menu.reset"), icon: "refresh", onselect: () => resetModule(moduleId) });
  if (isFixedModule(moduleId)) return items;
  const index = chain.chainOrder.indexOf(moduleId);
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
      disabled: index < 0 || index >= chain.chainOrder.length - 1,
      onselect: () => moveModule(moduleId, 1),
    },
  ];
}
