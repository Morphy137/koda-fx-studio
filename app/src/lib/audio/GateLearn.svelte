<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  import type { GateMeter } from "./types";

  interface Props {
    /** True while the engine runs. */
    running: boolean;
    /** True while the gate module is switched on. */
    gateEnabled: boolean;
    gate: GateMeter | null;
    onlearn: (learning: boolean) => void;
  }

  let { running, gateEnabled, gate, onlearn }: Props = $props();

  const learning = $derived(gate?.learning ?? false);
  const available = $derived(running && gateEnabled);
  const floor = $derived(gate?.learned_floor_db ?? null);
</script>

<div class="learn">
  <button type="button" disabled={!available && !learning} onclick={() => onlearn(!learning)}>
    {learning ? t("audio.gate.learn_finish") : t("audio.gate.learn_start")}
  </button>
  <p class="hint" role="status">
    {#if learning}
      {t("audio.gate.learn_running")}
    {:else if !available}
      {t("audio.gate.learn_unavailable")}
    {:else}
      {t("audio.gate.learn_hint")}
    {/if}
  </p>
  {#if floor !== null}
    <p class="hint">{t("audio.gate.learned_floor", { value: floor.toFixed(1) })}</p>
  {/if}
</div>

<style>
  .learn {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.5rem 1rem;
  }

  .hint {
    margin: 0;
    color: var(--muted);
    font-size: 0.85rem;
  }
</style>
