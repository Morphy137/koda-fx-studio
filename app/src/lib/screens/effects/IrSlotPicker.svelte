<script lang="ts">
  // Slot list of the convolution reverb: choose which of the user's impulse responses is used
  // (`fx_ir_reverb.ir`), load a file into a slot or empty it. A slot whose kept file is gone says so;
  // choosing it leaves the effect bypassed. The app ships no impulse responses.
  import { chain, impulseResponses, optionLabel, paramLabel, type ImpulseResponseInfo } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Badge, IconButton, Spinner, tooltip, type Hue } from "$lib/ui";

  interface Props {
    /** The `fx_ir_reverb.ir` parameter id. */
    paramId: string;
    uiHue: Hue;
  }

  let { paramId, uiHue }: Props = $props();

  const NONE = "none";
  const groupName = $props.id();
  const descriptor = $derived(chain.descriptor(paramId));
  const selected = $derived(String(chain.values[paramId] ?? NONE));
  const selectedInfo = $derived(impulseResponses.find(selected));
  let truncated = $state<Record<string, boolean>>({});

  function observeTruncation(node: HTMLElement, params: { id: string; text: string }) {
    let currentId = params.id;
    let rafId: number | undefined;
    const measure = () => {
      const isTruncated = node.scrollWidth > node.clientWidth;
      if (truncated[currentId] !== isTruncated) {
        truncated[currentId] = isTruncated;
      }
    };
    const scheduleMeasure = () => {
      if (rafId !== undefined) cancelAnimationFrame(rafId);
      rafId = requestAnimationFrame(() => {
        rafId = undefined;
        measure();
      });
    };
    const observer = new ResizeObserver(measure);
    observer.observe(node);
    scheduleMeasure();
    return {
      update(next: { id: string; text: string }) {
        currentId = next.id;
        void next.text;
        scheduleMeasure();
      },
      destroy() {
        if (rafId !== undefined) cancelAnimationFrame(rafId);
        observer.disconnect();
      },
    };
  }

  function slotName(slot: ImpulseResponseInfo): string {
    return slot.name ?? t("fx.ir_reverb.empty_slot");
  }

  function slotLabel(slot: ImpulseResponseInfo): string {
    return descriptor ? optionLabel(descriptor, slot.id) : slot.id;
  }

  function choose(id: string) {
    if (descriptor) chain.setParam(descriptor, id);
  }

  async function load(slot: ImpulseResponseInfo) {
    const imported = await impulseResponses.importInto(slot.id);
    if (imported && selected === NONE) choose(slot.id);
  }

  async function remove(slot: ImpulseResponseInfo) {
    await impulseResponses.remove(slot.id);
  }
</script>

<div class="picker">
  <div class="list" role="radiogroup" aria-label={descriptor ? paramLabel(descriptor) : ""}>
    {#each impulseResponses.slots as slot (slot.id)}
      {@const usable = slot.status !== "empty"}
      <div class={["row", selected === slot.id && "on", slot.status === "empty" && "empty"]}>
        <input
          type="radio"
          name={groupName}
          checked={selected === slot.id}
          disabled={!usable}
          aria-label={t("fx.ir_reverb.use", { slot: slotLabel(slot) })}
          onchange={() => choose(slot.id)}
          use:tooltip={{ text: slot.name ?? "", disabled: !slot.name || !truncated[slot.id] }}
        />
        <span
          class="name"
          use:observeTruncation={{ id: slot.id, text: slotName(slot) }}
          use:tooltip={{ text: slot.name ?? "", disabled: !slot.name || !truncated[slot.id] }}
        >
          {slotName(slot)}
        </span>
        {#if slot.status === "ready" && slot.duration_s !== null}
          <span class="meta">{t("fx.ir_reverb.seconds", { seconds: slot.duration_s.toFixed(1) })}</span>
        {:else if slot.status === "missing" || slot.status === "unreadable"}
          <Badge class="status" hue="danger" size="sm" icon="warning">{t(`fx.ir_reverb.status_${slot.status}`)}</Badge>
        {/if}
        <div class="actions">
          {#if impulseResponses.busySlot === slot.id}
            <Spinner size={16} />
          {:else}
            <IconButton
              icon="folder-open"
              variant="solid"
              hue={uiHue}
              size="sm"
              disabled={impulseResponses.busySlot !== null}
              label={t(slot.status === "empty" ? "fx.ir_reverb.load" : "fx.ir_reverb.replace", { slot: slotLabel(slot) })}
              onclick={() => load(slot)}
            />
          {/if}
          {#if usable}
            <IconButton
              icon="trash"
              variant="solid"
              hue="ink"
              size="sm"
              label={t("fx.ir_reverb.remove", { slot: slotLabel(slot) })}
              onclick={() => remove(slot)}
            />
          {/if}
        </div>
      </div>
    {/each}
  </div>

  {#if selectedInfo?.status === "missing" || selectedInfo?.status === "unreadable"}
    <p class="note warn">{t(`fx.ir_reverb.status_${selectedInfo.status}_note`)}</p>
  {:else if selected === NONE || !selectedInfo || selectedInfo.status === "empty"}
    <p class="note">{t("fx.ir_reverb.none_selected")}</p>
  {/if}
  <p class="hint">{t("fx.ir_reverb.hint")}</p>
</div>

<style>
  .picker {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--s-2);
    min-inline-size: 0;
    max-inline-size: 100%;
    flex: 1 1 100%;
  }

  .list {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--s-1);
    min-inline-size: 0;
  }

  .row {
    display: flex;
    align-items: center;
    gap: var(--s-2);
    min-inline-size: 0;
    min-height: var(--ctl-md);
    padding: 0 var(--s-2);
    border-radius: var(--r-md);
    background: var(--surface-2);
    color: var(--ink);
    font-size: var(--fs-sm);
  }

  .row.on {
    outline: 2px solid var(--c);
    outline-offset: -2px;
  }

  .row.empty .name {
    color: var(--ink-faint);
  }

  .name {
    flex: 0 1 auto;
    min-inline-size: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .meta {
    flex: none;
    white-space: nowrap;
    color: var(--ink-soft);
    font-variant-numeric: tabular-nums;
  }

  .row :global(.status) {
    flex: none;
  }

  .actions {
    display: flex;
    align-items: center;
    gap: var(--s-2);
    flex: none;
    margin-inline-start: auto;
  }

  input[type="radio"] {
    flex: none;
    accent-color: var(--c);
  }

  .note {
    margin: 0;
    color: var(--ink-soft);
    font-size: var(--fs-sm);
  }

  .note.warn {
    color: var(--danger);
  }

  .hint {
    margin: 0;
    color: var(--ink-faint);
    font-size: var(--fs-xs);
  }
</style>
