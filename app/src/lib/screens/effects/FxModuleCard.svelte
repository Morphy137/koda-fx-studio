<script lang="ts">
  // Expanded editor panel for a single FX module: wraps ModulePanel with reset, remove,
  // ModuleSwitch and close actions, primary controls, and an Advanced fold for secondary
  // parameters (plus Radio's PTT trigger).
  import { chain, isChoice, moduleLabel, moduleVisual, type ModuleView, type ParamDescriptor } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import AdvancedParams from "$lib/screens/voice/controls/AdvancedParams.svelte";
  import ModuleSwitch from "$lib/screens/voice/controls/ModuleSwitch.svelte";
  import ParamField from "$lib/screens/voice/controls/ParamField.svelte";
  import ParamKnob from "$lib/screens/voice/controls/ParamKnob.svelte";
  import { controlHue } from "$lib/screens/voice/modules";
  import { Button, IconButton, ModulePanel } from "$lib/ui";
  import IrPicker from "./IrPicker.svelte";

  interface Props {
    module: ModuleView;
    masterEnabled: boolean;
    /** Disables the module and hides its tile. */
    onremove: () => void;
    /** Closes the expanded editor panel without disabling the module. */
    onclose: () => void;
  }

  const RADIO_MODULE = "fx_radio";
  const IR_REVERB_MODULE = "fx_ir_reverb";
  const IR_PARAM_ID = "fx_ir_reverb.ir";

  // Primary controls shown in the panel body (most audible first; mix always primary).
  const PRIMARY_PARAMS: Record<string, readonly string[]> = {
    fx_autotune: ["fx_autotune.key", "fx_autotune.scale", "fx_autotune.speed_ms"],
    fx_vocoder: ["fx_vocoder.carrier_hz", "fx_vocoder.bands", "fx_vocoder.mix"],
    fx_pitch: ["fx_pitch.pitch_semitones", "fx_pitch.formant_semitones"],
    fx_ringmod: ["fx_ringmod.carrier_hz", "fx_ringmod.mix"],
    fx_bitcrusher: ["fx_bitcrusher.bit_depth", "fx_bitcrusher.sample_rate_hz", "fx_bitcrusher.mix"],
    fx_radio: ["fx_radio.drive_db", "fx_radio.noise_level", "fx_radio.mix"],
    fx_delay: ["fx_delay.time_ms", "fx_delay.feedback", "fx_delay.mix"],
    fx_reverb: ["fx_reverb.size", "fx_reverb.decay_time_s", "fx_reverb.mix"],
    fx_ir_reverb: ["fx_ir_reverb.pre_delay_ms", "fx_ir_reverb.mix"],
  };

  let { module, masterEnabled, onremove, onclose }: Props = $props();

  const visual = $derived(moduleVisual(module.id));
  const knobHue = $derived(controlHue(visual.hue));
  const moduleOn = $derived(chain.moduleEnabled(module.id) !== false);
  const visuallyMuted = $derived(!masterEnabled || !moduleOn);

  const primaryIds = $derived<string[]>([...(PRIMARY_PARAMS[module.id] ?? [])]);
  const primaryParams = $derived.by(() => {
    if (primaryIds.length === 0) return module.params;
    const byId = new Map<string, ParamDescriptor>(
      module.params.map((descriptor) => [descriptor.id, descriptor]),
    );
    return primaryIds
      .map((id) => byId.get(id))
      .filter((descriptor): descriptor is ParamDescriptor => descriptor !== undefined);
  });
  const primaryChoices = $derived(primaryParams.filter(isChoice));
  const primaryKnobs = $derived(primaryParams.filter((descriptor) => !isChoice(descriptor)));
  const excludedIds = $derived(
    module.id === IR_REVERB_MODULE ? [...primaryIds, IR_PARAM_ID] : primaryIds,
  );
  const hasAdvanced = $derived(
    module.id === RADIO_MODULE ||
      module.params.some((descriptor) => !excludedIds.includes(descriptor.id)),
  );

  let pttPressed = $state(false);

  function resetModule() {
    for (const descriptor of module.params) {
      chain.setParam(descriptor, descriptor.default);
    }
  }

  function startPtt() {
    if (pttPressed) return;
    pttPressed = true;
    void chain.radioPttStart();
  }

  function endPtt() {
    if (!pttPressed) return;
    pttPressed = false;
    void chain.radioPttEnd();
  }

  function onPttKeyDown(event: KeyboardEvent) {
    if (event.repeat || (event.key !== " " && event.key !== "Enter")) return;
    startPtt();
  }

  function onPttKeyUp(event: KeyboardEvent) {
    if (event.key === " " || event.key === "Enter") endPtt();
  }
</script>

<ModulePanel
  title={moduleLabel(module.id)}
  icon={visual.icon}
  hue={visual.hue}
  muted={visuallyMuted}
  headingLevel={3}
>
  {#snippet actions()}
    <IconButton
      icon="refresh"
      variant="solid"
      hue="ink"
      size="sm"
      label={t("effects.modules.reset", { module: moduleLabel(module.id) })}
      onclick={resetModule}
    />
    <IconButton
      icon="trash"
      variant="solid"
      hue="ink"
      size="sm"
      label={t("effects.modules.remove", { module: moduleLabel(module.id) })}
      onclick={onremove}
    />
    <ModuleSwitch moduleId={module.id} />
    <IconButton
      icon="close"
      variant="solid"
      hue="ink"
      size="sm"
      label={t("effects.modules.close", { module: moduleLabel(module.id) })}
      onclick={onclose}
    />
  {/snippet}

  {#if module.id === IR_REVERB_MODULE}
    <IrPicker paramId={IR_PARAM_ID} uiHue={visual.hue} />
  {/if}

  {#if primaryParams.length > 0}
    <div class="knobs">
      {#if primaryChoices.length > 0}
        <div class="choices">
          {#each primaryChoices as descriptor (descriptor.id)}
            <ParamField {descriptor} hue={knobHue} uiHue={visual.hue} />
          {/each}
        </div>
      {/if}
      {#each primaryKnobs as descriptor (descriptor.id)}
        <ParamKnob id={descriptor.id} size="md" hue={knobHue} />
      {/each}
    </div>
  {/if}

  {#if hasAdvanced}
    <AdvancedParams
      moduleId={module.id}
      exclude={excludedIds}
      hue={knobHue}
      uiHue={visual.hue}
    >
      {#if module.id === RADIO_MODULE}
        <Button
          class="ptt-button"
          size="sm"
          variant="soft"
          hue={visual.hue}
          icon="volume"
          aria-pressed={pttPressed}
          onpointerdown={startPtt}
          onpointerup={endPtt}
          onpointercancel={endPtt}
          onpointerleave={endPtt}
          onblur={endPtt}
          onkeydown={onPttKeyDown}
          onkeyup={onPttKeyUp}
        >
          {t("effects.modules.radio_ptt")}
        </Button>
      {/if}
    </AdvancedParams>
  {/if}
</ModulePanel>

<style>
  .knobs {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-start;
    min-inline-size: 0;
    gap: var(--s-4) var(--s-5);
  }

  .choices {
    display: grid;
    flex: none;
    align-content: start;
    gap: var(--s-2);
    width: 9.5rem;
  }

  .choices :global(button) {
    width: 100%;
  }

  :global(.module-panel .ptt-button) {
    align-self: center;
  }
</style>
