<script lang="ts">
  // Shared FX module controls: optional IR picker, primary choice fields and dials, and the
  // secondary parameters fold (plus Radio's push-to-talk trigger). Reused by both the chain
  // editor card and the Effects Market inspector.
  import { chain, isChoice, moduleVisual, type ModuleView, type ParamDescriptor } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import AdvancedParams from "$lib/screens/voice/controls/AdvancedParams.svelte";
  import ParamField from "$lib/screens/voice/controls/ParamField.svelte";
  import ParamKnob from "$lib/screens/voice/controls/ParamKnob.svelte";
  import { controlHue } from "$lib/screens/voice/modules";
  import { Button } from "$lib/ui";
  import IrPicker from "./IrPicker.svelte";

  interface Props {
    module: ModuleView;
  }

  const RADIO_MODULE = "fx_radio";
  const BLEEP_MODULE = "fx_bleep";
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
    fx_harmonizer: ["fx_harmonizer.interval", "fx_harmonizer.stereo_width", "fx_harmonizer.mix"],
    fx_chorus: ["fx_chorus.depth_ms", "fx_chorus.rate_hz", "fx_chorus.mix"],
    fx_whisper: ["fx_whisper.breathiness", "fx_whisper.tone_hz", "fx_whisper.mix"],
    fx_distortion: ["fx_distortion.mode", "fx_distortion.drive_db", "fx_distortion.mix"],
    fx_spatial_8d: ["fx_spatial_8d.speed_hz", "fx_spatial_8d.depth", "fx_spatial_8d.mix"],
    fx_underwater: ["fx_underwater.depth", "fx_underwater.bubbles", "fx_underwater.mix"],
    fx_shimmer: ["fx_shimmer.shimmer", "fx_shimmer.decay_s", "fx_shimmer.mix"],
    fx_reverse_echo: ["fx_reverse_echo.time_ms", "fx_reverse_echo.feedback", "fx_reverse_echo.mix"],
    fx_vintage_tape: ["fx_vintage_tape.mode", "fx_vintage_tape.wear", "fx_vintage_tape.mix"],
    fx_packet_loss: ["fx_packet_loss.drop_rate", "fx_packet_loss.freeze_chance", "fx_packet_loss.mix"],
    fx_cyber_sweep: ["fx_cyber_sweep.mode", "fx_cyber_sweep.rate_hz", "fx_cyber_sweep.depth", "fx_cyber_sweep.mix"],
    fx_tremolo: ["fx_tremolo.shape", "fx_tremolo.rate_hz", "fx_tremolo.depth", "fx_tremolo.mix"],
    fx_bleep: ["fx_bleep.mode", "fx_bleep.frequency_hz", "fx_bleep.level_db"],
    fx_stutter: ["fx_stutter.chance", "fx_stutter.slice_ms", "fx_stutter.mix"],
    fx_wobble: ["fx_wobble.mode", "fx_wobble.speed_hz", "fx_wobble.intensity", "fx_wobble.mix"],
    fx_voice_synth: ["fx_voice_synth.waveform", "fx_voice_synth.octave", "fx_voice_synth.mix"],
  };

  let { module }: Props = $props();

  const visual = $derived(moduleVisual(module.id));
  const knobHue = $derived(controlHue(visual.hue));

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
  const primaryParamIds = $derived(primaryParams.map((descriptor) => descriptor.id));
  const excludedIds = $derived(
    module.id === IR_REVERB_MODULE ? [...primaryParamIds, IR_PARAM_ID] : primaryParamIds,
  );
  const hasAdvanced = $derived(
    module.id === RADIO_MODULE ||
      module.params.some((descriptor) => !excludedIds.includes(descriptor.id)),
  );

  let pttPressed = $state(false);
  let bleepPressed = $state(false);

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

  function startBleep() {
    if (bleepPressed) return;
    bleepPressed = true;
    void chain.bleepStart();
  }

  function endBleep() {
    if (!bleepPressed) return;
    bleepPressed = false;
    void chain.bleepEnd();
  }

  function onBleepKeyDown(event: KeyboardEvent) {
    if (event.repeat || (event.key !== " " && event.key !== "Enter")) return;
    startBleep();
  }

  function onBleepKeyUp(event: KeyboardEvent) {
    if (event.key === " " || event.key === "Enter") endBleep();
  }

  $effect(() => {
    const id = module.id;
    return () => {
      if (id === RADIO_MODULE && pttPressed) {
        pttPressed = false;
        void chain.radioPttEnd();
      }
      if (id === BLEEP_MODULE && bleepPressed) {
        bleepPressed = false;
        void chain.bleepEnd();
      }
    };
  });
</script>

{#if module.id === IR_REVERB_MODULE}
  <IrPicker paramId={IR_PARAM_ID} uiHue={visual.hue} />
{/if}

{#if primaryChoices.length > 0}
  <div class="choices">
    {#each primaryChoices as descriptor (descriptor.id)}
      <ParamField {descriptor} hue={knobHue} uiHue={visual.hue} fit />
    {/each}
  </div>
{/if}

{#if module.id === BLEEP_MODULE}
  <div class="bleep">
    <Button
      class="bleep-button"
      size="md"
      variant="soft"
      hue={visual.hue}
      icon="fx-bleep"
      aria-pressed={bleepPressed}
      onpointerdown={startBleep}
      onpointerup={endBleep}
      onpointercancel={endBleep}
      onpointerleave={endBleep}
      onblur={endBleep}
      onkeydown={onBleepKeyDown}
      onkeyup={onBleepKeyUp}
    >
      {t("effects.modules.bleep_hold")}
    </Button>
  </div>
{/if}

{#if primaryKnobs.length > 0}
  <div class="knobs">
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

<style>
  /* Choice fields get whole rows of their own (side by side only when each still has room), so a
     segmented control never spills over the dials below. */
  .choices {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 11rem), 1fr));
    align-items: end;
    gap: var(--s-3);
    min-inline-size: 0;
  }

  .bleep :global(.bleep-button) {
    width: 100%;
  }

  /* A regular dial grid: three per row in the catalog inspector, so no dial is stranded alone. */
  .knobs {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(5.5rem, 1fr));
    justify-items: center;
    align-items: start;
    gap: var(--s-4) var(--s-3);
    min-inline-size: 0;
  }

  :global(.module-panel .ptt-button) {
    align-self: center;
  }
</style>
