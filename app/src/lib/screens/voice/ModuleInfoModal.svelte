<script module lang="ts">
  // Shared state for the "How it works" modal of voice modules, so both the module editor's
  // header info button and a chain tile's context menu open the same guide.
  class ModuleInfoState {
    open = $state(false);
    moduleId = $state<string | null>(null);

    show(id: string): void {
      this.moduleId = id;
      this.open = true;
    }
  }

  export const moduleInfo = new ModuleInfoState();
</script>

<script lang="ts">
  import { onDestroy } from "svelte";
  import { moduleLabel, moduleVisual } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Icon, Modal } from "$lib/ui";

  interface Props {
    moduleId: string;
  }

  const HEADER_ICON_SIZE = 24;

  const CONTROL_KEYS: Record<string, readonly string[]> = {
    input_gain: ["gain", "meter"],
    denoise: ["mix", "reduction", "voice_ring"],
    gate: ["threshold", "learn", "range", "hold"],
    eq: ["graph", "type_freq", "gain_q", "flatten"],
    compressor: ["threshold", "ratio", "makeup", "advanced"],
    deesser: ["listen", "frequency", "threshold", "range"],
    saturation: ["drive", "mix", "character", "output_trim"],
    limiter: ["ceiling", "release", "readouts"],
    output_gain: ["gain", "loudness"],
  };

  let { moduleId }: Props = $props();

  const visual = $derived(moduleVisual(moduleId));
  const controlKeys = $derived(CONTROL_KEYS[moduleId] ?? []);

  onDestroy(() => {
    if (moduleInfo.moduleId === moduleId && moduleInfo.open) moduleInfo.open = false;
  });
</script>

<Modal
  bind:open={moduleInfo.open}
  label={moduleLabel(moduleId)}
  hue={visual.hue}
  size="md"
  closeLabel={t("common.close")}
>
  {#snippet header()}
    <span class="head-icon" aria-hidden="true"><Icon name={visual.icon} size={HEADER_ICON_SIZE} /></span>
    <h2 class="display head-title">{moduleLabel(moduleId)}</h2>
  {/snippet}

  <div class="guide">
    <section class="block">
      <h3 class="eyebrow">{t("voice.info.what_title")}</h3>
      <p class="body-text">{t(`voice.info.${moduleId}.what`)}</p>
    </section>

    <section class="block">
      <h3 class="eyebrow">{t("voice.info.when_title")}</h3>
      <p class="body-text">{t(`voice.info.${moduleId}.when`)}</p>
    </section>

    <section class="block">
      <h3 class="eyebrow">{t("voice.info.controls_title")}</h3>
      <ul class="controls" role="list">
        {#each controlKeys as key (key)}
          <li class="ctrl-item">
            <strong class="ctrl-name">{t(`voice.info.${moduleId}.controls.${key}.label`)}</strong>
            <span class="ctrl-desc">{t(`voice.info.${moduleId}.controls.${key}.desc`)}</span>
          </li>
        {/each}
      </ul>
    </section>
  </div>
</Modal>

<style>
  .head-icon {
    display: grid;
    place-items: center;
    flex: none;
  }

  .head-title {
    flex: 1;
    min-width: 0;
    padding-top: 0.2em;
    font-size: var(--fs-xl);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .guide {
    display: grid;
    gap: var(--s-4);
  }

  .block {
    display: grid;
    gap: var(--s-2);
  }

  .body-text {
    font-size: var(--fs-md);
    line-height: 1.5;
    color: var(--ink);
  }

  .controls {
    display: grid;
    gap: var(--s-2);
  }

  .ctrl-item {
    display: grid;
    gap: var(--s-1);
    padding: var(--s-3);
    border-radius: var(--r-md);
    background: var(--surface-2);
  }

  .ctrl-name {
    font-weight: 700;
    font-size: var(--fs-sm);
    color: var(--ink);
  }

  .ctrl-desc {
    font-size: var(--fs-sm);
    line-height: 1.45;
    color: var(--ink-soft);
  }
</style>
