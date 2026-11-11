<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  import EqBandsTable from "./EqBandsTable.svelte";
  import EqCurve from "./EqCurve.svelte";
  import GainReductionBar from "./GainReductionBar.svelte";
  import GateLearn from "./GateLearn.svelte";
  import ModuleSection from "./ModuleSection.svelte";
  import ParamControl from "./ParamControl.svelte";
  import LoudnessReadout from "./LoudnessReadout.svelte";
  import { formatMilliseconds } from "./format";
  import { moduleLabel, presetHint, presetLabel } from "./labels";
  import type { ModuleView } from "./params";
  import type { AudioStore } from "./store.svelte";

  interface Props {
    audio: AudioStore;
  }

  let { audio }: Props = $props();

  /** Parameters shown in the always-visible essentials area instead of a section. */
  const ESSENTIAL_PARAM_IDS = ["input_gain.gain_db", "output_gain.gain_db"];
  const EQ_MODULE_ID = "eq";
  const GATE_MODULE_ID = "gate";
  const DENOISE_MODULE_ID = "denoise";
  const COMPRESSOR_MODULE_ID = "compressor";
  const DEESSER_MODULE_ID = "deesser";
  const LIMITER_MODULE_ID = "limiter";
  const PERCENT = 100;

  const chain = $derived(audio.chain);
  const meters = $derived(audio.snapshot?.meters ?? null);
  const essentials = $derived(
    ESSENTIAL_PARAM_IDS.map((id) => chain.descriptor(id)).filter(
      (descriptor) => descriptor !== undefined,
    ),
  );
  const sections = $derived(
    chain.modules.filter(
      (module) => !module.params.every((param) => ESSENTIAL_PARAM_IDS.includes(param.id)),
    ),
  );
  const hint = $derived(chain.preset === null ? null : presetHint(chain.preset));
  const latency = $derived.by(() => {
    const ms = formatMilliseconds(meters?.latency_ms);
    if (ms === null || meters === null) return t("audio.diagnostics.unavailable");
    return t("audio.chain.latency_value", { ms, frames: meters.latency_frames });
  });

  function isEnabled(module: ModuleView): boolean | null {
    return module.enabled === null ? null : chain.values[module.enabled.id] !== false;
  }

  function toggle(module: ModuleView, enabled: boolean) {
    if (module.enabled) chain.setParam(module.enabled, enabled);
  }

  function onPreset(event: Event) {
    const id = (event.currentTarget as HTMLSelectElement).value;
    if (id) void chain.applyPreset(id);
  }
</script>

{#snippet meterSummary(moduleId: string)}
  {#if meters}
    {#if moduleId === GATE_MODULE_ID}
      <div class="gate-state">
        <span class="dot" class:open={meters.gate.open} aria-hidden="true"></span>
        <span role="status">
          {meters.gate.open ? t("audio.meter.gate_open") : t("audio.meter.gate_closed")}
        </span>
        <div class="gate-reduction">
          <GainReductionBar
            label={t("audio.meter.gain_reduction")}
            reductionDb={meters.gate.gain_reduction_db}
          />
        </div>
      </div>
    {:else if moduleId === COMPRESSOR_MODULE_ID}
      <GainReductionBar
        label={t("audio.meter.gain_reduction")}
        reductionDb={meters.compressor.gain_reduction_db}
      />
    {:else if moduleId === DEESSER_MODULE_ID}
      <GainReductionBar
        label={t("audio.meter.gain_reduction")}
        reductionDb={meters.deesser.gain_reduction_db}
      />
    {:else if moduleId === LIMITER_MODULE_ID}
      <GainReductionBar
        label={t("audio.meter.gain_reduction")}
        reductionDb={meters.limiter.gain_reduction_db}
      />
    {:else if moduleId === DENOISE_MODULE_ID}
      <div class="voice">
        <span>{t("audio.meter.voice")}</span>
        <div
          class="voice-bar"
          role="meter"
          aria-label={t("audio.meter.voice")}
          aria-valuemin={0}
          aria-valuemax={PERCENT}
          aria-valuenow={Math.round(meters.denoise.voice_probability * PERCENT)}
        >
          <div class="voice-fill" style:width="{meters.denoise.voice_probability * PERCENT}%"></div>
        </div>
        {#if !meters.denoise.active}
          <span>{t("audio.meter.denoise_inactive")}</span>
        {/if}
      </div>
    {/if}
  {/if}
{/snippet}

<section class="card" aria-labelledby="chain-heading">
  <h2 id="chain-heading">{t("audio.chain.title")}</h2>

  {#if !chain.loaded}
    <p class="muted">{t("audio.chain.loading")}</p>
  {:else}
    <div class="essentials">
      <div class="control">
        <label for="preset-select">{t("audio.chain.preset")}</label>
        <select id="preset-select" value={chain.preset ?? ""} onchange={onPreset}>
          {#if chain.preset === null}
            <option value="" disabled>{t("audio.chain.preset_custom")}</option>
          {/if}
          {#each chain.presets as id (id)}
            <option value={id}>{presetLabel(id)}</option>
          {/each}
        </select>
      </div>
      {#if hint}
        <p class="muted">{hint}</p>
      {/if}
      {#each essentials as descriptor (descriptor.id)}
        <ParamControl
          {descriptor}
          value={chain.values[descriptor.id]}
          onchange={(value) => chain.setParam(descriptor, value)}
        />
      {/each}
      <LoudnessReadout
        momentaryLufs={audio.running ? (meters?.momentary_lufs ?? null) : null}
        shortTermLufs={audio.running ? (meters?.short_term_lufs ?? null) : null}
      />
      <p class="muted latency">
        {t("audio.chain.latency")}: <strong>{latency}</strong>
      </p>
    </div>

    <div class="modules">
      {#each sections as module (module.id)}
        {#snippet summaryFor()}
          {@render meterSummary(module.id)}
        {/snippet}
        <ModuleSection
          moduleId={module.id}
          title={moduleLabel(module.id)}
          enabled={isEnabled(module)}
          ontoggle={(enabled) => toggle(module, enabled)}
          summary={summaryFor}
        >
          {#if module.id === EQ_MODULE_ID}
            <EqCurve {chain} dimmed={isEnabled(module) === false} />
            <EqBandsTable {chain} params={module.params} />
          {:else}
            {#if module.id === GATE_MODULE_ID}
              <GateLearn
                running={audio.running}
                gateEnabled={isEnabled(module) !== false}
                gate={meters?.gate ?? null}
                onlearn={(learning) => chain.gateLearn(learning)}
              />
            {/if}
            {#each module.params as descriptor (descriptor.id)}
              <ParamControl
                {descriptor}
                value={chain.values[descriptor.id]}
                onchange={(value) => chain.setParam(descriptor, value)}
              />
            {/each}
          {/if}
        </ModuleSection>
      {/each}
    </div>
  {/if}
</section>

<style>
  .card {
    padding: 1rem 1.25rem;
    border-radius: 12px;
    background: var(--surface);
    border: 1px solid #2a2d38;
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
  }

  h2 {
    margin: 0;
    font-size: 1rem;
  }

  .muted {
    margin: 0;
    color: var(--muted);
    font-size: 0.85rem;
  }

  .essentials,
  .modules {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }

  .control {
    display: grid;
    grid-template-columns: 11rem 1fr;
    align-items: center;
    gap: 0.75rem;
  }

  .control select {
    justify-self: start;
  }

  .latency strong {
    color: var(--text);
    font-variant-numeric: tabular-nums;
  }

  .gate-state,
  .voice {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    font-size: 0.8rem;
    color: var(--muted);
  }

  .gate-reduction {
    flex: 1;
    min-width: 12rem;
  }

  .card :global(select),
  .card :global(button) {
    background: var(--surface);
    color: var(--text);
    border: 1px solid #2a2d38;
    border-radius: 6px;
    padding: 0.25rem 0.6rem;
    font: inherit;
  }

  .card :global(button:disabled) {
    opacity: 0.5;
  }

  .dot {
    width: 0.7rem;
    height: 0.7rem;
    border-radius: 50%;
    background: #3a3f50;
  }

  .dot.open {
    background: var(--accent);
  }

  .voice-bar {
    width: 6rem;
    height: 0.6rem;
    border-radius: 4px;
    background: #0b0c10;
    border: 1px solid #2a2d38;
    overflow: hidden;
  }

  .voice-fill {
    height: 100%;
    background: var(--accent);
  }
</style>
