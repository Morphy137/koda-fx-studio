<script lang="ts">
  // Editor card for a single FX module: coloured header band with icon, name, status badge, reset,
  // remove and ModuleSwitch, a fixed single-row primary control area for uniform collapsed card height
  // (choices stack in one column beside the knobs), and an Advanced fold for secondary parameters
  // (plus Radio's PTT trigger).
  import { chain, isChoice, moduleLabel, moduleVisual, type ModuleView, type ParamDescriptor } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import AdvancedParams from "$lib/screens/voice/controls/AdvancedParams.svelte";
  import ModuleSwitch from "$lib/screens/voice/controls/ModuleSwitch.svelte";
  import ParamField from "$lib/screens/voice/controls/ParamField.svelte";
  import ParamKnob from "$lib/screens/voice/controls/ParamKnob.svelte";
  import IrSlotPicker from "./IrSlotPicker.svelte";
  import { controlHue } from "$lib/screens/voice/modules";
  import { Badge, Button, Icon, IconButton, hueStyle } from "$lib/ui";

  interface Props {
    module: ModuleView;
    masterEnabled: boolean;
    /** Disables the module and hides its card. */
    onremove: () => void;
  }

  const ICON_SIZE = 24;
  const RADIO_MODULE = "fx_radio";
  const IR_REVERB_MODULE = "fx_ir_reverb";
  const IR_PARAM_ID = "fx_ir_reverb.ir";

  // Primary controls shown in every card's collapsed body (most audible first; mix always primary).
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

  let { module, masterEnabled, onremove }: Props = $props();

  const titleId = $props.id();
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
  const hasAdvanced = $derived(
    module.id === RADIO_MODULE ||
      module.params.some((descriptor) => !primaryIds.includes(descriptor.id)),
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

<section class="fx-module" style={hueStyle(visual.hue)} aria-labelledby={titleId}>
  <header class="band">
    <span class="mark" aria-hidden="true"><Icon name={visual.icon} size={ICON_SIZE} /></span>
    <h3 id={titleId} class="display">{moduleLabel(module.id)}</h3>
    {#if !moduleOn}
      <Badge hue="ink" size="sm">{t("voice.editor.bypassed")}</Badge>
    {:else if !masterEnabled}
      <Badge hue="ink" size="sm">{t("effects.master.off_badge")}</Badge>
    {/if}
    <span class="spacer"></span>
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
  </header>

  <div class={["body", visuallyMuted && "bypassed"]}>
    {#if primaryParams.length > 0}
      <div class="knobs">
        {#if module.id === IR_REVERB_MODULE}
          <IrSlotPicker paramId={IR_PARAM_ID} uiHue={visual.hue} />
        {/if}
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
        exclude={primaryIds}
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
  </div>
</section>

<style>
  .fx-module {
    min-width: 0;
    border-radius: var(--r-xl);
    background: var(--surface);
    box-shadow: 0 var(--lift-2) 0 var(--c-deep);
    overflow: hidden;
  }

  .band {
    display: flex;
    align-items: center;
    gap: var(--s-3);
    height: 56px;
    padding: var(--s-3) var(--s-4);
    background: var(--c);
    color: var(--on-c);
  }

  .mark {
    display: grid;
    flex: none;
    place-items: center;
  }

  h3 {
    min-width: 0;
    padding-top: 0.2em;
    overflow: hidden;
    font-size: var(--fs-lg);
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .spacer {
    flex: 1;
  }

  .body {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: 1fr auto;
    align-items: start;
    min-height: 224px;
    gap: var(--s-3);
    padding: var(--s-4) var(--s-5);
    transition:
      opacity var(--dur-3) var(--ease-out),
      filter var(--dur-3) var(--ease-out);
  }

  /* Reflects bypassed module or bypassed Master FX without blocking parameter inspection/editing. */
  .bypassed {
    opacity: 0.58;
    filter: saturate(0.45);
  }

  .knobs {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-start;
    min-inline-size: 0;
    min-height: 120px;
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

  .body :global(.ptt-button) {
    align-self: center;
  }
</style>
