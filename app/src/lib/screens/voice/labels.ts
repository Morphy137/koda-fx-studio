// Knob captions: short labels (`voice.short.*`) where the full parameter name is too long to sit
// under a dial, falling back to the full label.
import { paramLabel, type ParamDescriptor } from "$lib/audio";
import { t } from "$lib/i18n/index.svelte";

export function shortLabel(descriptor: ParamDescriptor): string {
  for (const key of [`voice.short.${descriptor.module}.${descriptor.name}`, `voice.short.${descriptor.name}`]) {
    const text = t(key);
    if (text !== key) return text;
  }
  return paramLabel(descriptor);
}
