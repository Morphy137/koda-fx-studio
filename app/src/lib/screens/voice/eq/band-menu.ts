// The context menu of an equaliser node: switch the band, reset it, change its filter type.
import { chain, isChoice, optionLabel } from "$lib/audio";
import { t } from "$lib/i18n/index.svelte";
import type { MenuItem } from "$lib/ui";
import { bandParamId, resetBand } from "./eq-bands";

export function bandMenuItems(number: number): MenuItem[] {
  const enabledDescriptor = chain.descriptor(bandParamId(number, "enabled"));
  const kindDescriptor = chain.descriptor(bandParamId(number, "kind"));
  const enabled = chain.values[bandParamId(number, "enabled")] !== false;
  const currentKind = chain.values[bandParamId(number, "kind")];
  const items: MenuItem[] = [{ kind: "heading", label: t("audio.eq.band", { n: number }) }];
  if (enabledDescriptor) {
    items.push({
      id: "toggle",
      label: enabled ? t("voice.menu.disable") : t("voice.menu.enable"),
      icon: "power",
      onselect: () => chain.setParam(enabledDescriptor, !enabled),
    });
  }
  items.push({ id: "reset", label: t("voice.eq.reset_band"), icon: "refresh", onselect: () => resetBand(number) });
  if (kindDescriptor && isChoice(kindDescriptor)) {
    items.push(
      { kind: "separator" },
      {
        kind: "submenu",
        id: "kind",
        label: t("audio.param.eq.kind"),
        icon: "equalizer",
        items: kindDescriptor.options.map((option) => ({
          kind: "radio" as const,
          id: option,
          label: optionLabel(kindDescriptor, option),
          checked: currentKind === option,
          onselect: () => chain.setParam(kindDescriptor, option),
        })),
      },
    );
  }
  return items;
}
