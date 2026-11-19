<script lang="ts">
  // Impulse-response selector for the convolution reverb (`fx_ir_reverb.ir`): wraps ItemPicker
  // over the user's dynamic library, allowing selection, clearing to "none", adding new files,
  // replacing in place, and removing entries. The app ships no impulse responses.
  import { chain, impulseResponses, paramLabel } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { ItemPicker, type Hue, type ItemPickerOption } from "$lib/ui";

  interface Props {
    /** The `fx_ir_reverb.ir` parameter id. */
    paramId: string;
    uiHue: Hue;
  }

  let { paramId, uiHue }: Props = $props();

  const NONE = "none";

  const descriptor = $derived(chain.descriptor(paramId));
  const selectedId = $derived(String(chain.values[paramId] ?? NONE));
  const pickerValue = $derived(selectedId === NONE ? null : selectedId);
  const selectedInfo = $derived(selectedId === NONE ? undefined : impulseResponses.find(selectedId));

  const pickerItems = $derived<ItemPickerOption[]>(
    impulseResponses.items.map((item) => ({
      value: item.id,
      label: item.name,
      meta:
        item.status === "ready" && item.duration_s !== null
          ? t("fx.ir_reverb.seconds", { seconds: item.duration_s.toFixed(1) })
          : undefined,
      badge:
        item.status === "missing" || item.status === "unreadable"
          ? t(`fx.ir_reverb.status_${item.status}`)
          : undefined,
      badgeHue: item.status === "missing" || item.status === "unreadable" ? "danger" : undefined,
    })),
  );

  function choose(id: string) {
    if (descriptor) chain.setParam(descriptor, id);
  }

  async function handleAdd() {
    const added = await impulseResponses.add();
    if (added) choose(added.id);
  }

  async function handleReplace(id: string) {
    await impulseResponses.replace(id);
  }

  async function handleRemove(id: string) {
    const removed = await impulseResponses.remove(id);
    if (removed && selectedId === id) {
      choose(NONE);
    }
  }
</script>

<div class="ir-picker">
  <ItemPicker
    value={pickerValue}
    items={pickerItems}
    placeholder={t("fx.ir_reverb.placeholder")}
    noneLabel={t("fx.ir_reverb.none_option")}
    addLabel={t("fx.ir_reverb.add_file")}
    label={descriptor ? paramLabel(descriptor) : t("audio.param.fx_ir_reverb.ir")}
    replaceLabel={t("fx.ir_reverb.replace_selected")}
    removeLabel={t("fx.ir_reverb.remove_selected")}
    removeItemLabel={(item) => t("fx.ir_reverb.remove_item", { name: item.label })}
    hue={uiHue}
    busy={impulseResponses.busy}
    onchange={(next) => choose(next ?? NONE)}
    onadd={handleAdd}
    onreplace={handleReplace}
    onremove={handleRemove}
  />

  {#if selectedInfo?.status === "missing" || selectedInfo?.status === "unreadable"}
    <p class="note">{t(`fx.ir_reverb.status_${selectedInfo.status}_note`)}</p>
  {/if}
  <p class="hint">{t("fx.ir_reverb.hint")}</p>
</div>

<style>
  .ir-picker {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--s-2);
    min-inline-size: 0;
  }

  .note {
    margin: 0;
    color: var(--danger);
    font-size: var(--fs-sm);
  }

  .hint {
    margin: 0;
    color: var(--ink-faint);
    font-size: var(--fs-xs);
  }
</style>
