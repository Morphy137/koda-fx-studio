<script lang="ts">
  // Editor card for a single FX module: coloured header band with icon, name, status badge, reset
  // and ModuleSwitch, plus auto-generated parameter knobs and booleans from `module.params`.
  import { chain, isFloat, moduleLabel, moduleVisual, type ModuleView } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import ModuleSwitch from "$lib/screens/voice/controls/ModuleSwitch.svelte";
  import ParamField from "$lib/screens/voice/controls/ParamField.svelte";
  import ParamKnob from "$lib/screens/voice/controls/ParamKnob.svelte";
  import { controlHue } from "$lib/screens/voice/modules";
  import { Badge, Button, Icon, IconButton, hueStyle } from "$lib/ui";

  interface Props {
    module: ModuleView;
    masterEnabled: boolean;
  }

  const ICON_SIZE = 24;
  const RADIO_MODULE = "fx_radio";

  let { module, masterEnabled }: Props = $props();

  const titleId = $props.id();
  const visual = $derived(moduleVisual(module.id));
  const knobHue = $derived(controlHue(visual.hue));
  const moduleOn = $derived(chain.moduleEnabled(module.id) !== false);
  const visuallyMuted = $derived(!masterEnabled || !moduleOn);

  const floatParams = $derived(module.params.filter((descriptor) => isFloat(descriptor)));
  const extraParams = $derived(module.params.filter((descriptor) => !isFloat(descriptor)));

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
    <ModuleSwitch moduleId={module.id} />
  </header>

  <div class={["body", visuallyMuted && "bypassed"]}>
    {#if floatParams.length > 0}
      <div class="knobs">
        {#each floatParams as descriptor (descriptor.id)}
          <ParamKnob id={descriptor.id} size="md" hue={knobHue} />
        {/each}
      </div>
    {/if}

    {#if extraParams.length > 0 || module.id === RADIO_MODULE}
      <div class="extras">
        {#each extraParams as descriptor (descriptor.id)}
          <ParamField {descriptor} hue={knobHue} uiHue={visual.hue} />
        {/each}
        {#if module.id === RADIO_MODULE}
          <Button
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
      </div>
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
    gap: var(--s-4);
    padding: var(--s-4) var(--s-5) var(--s-5);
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
    gap: var(--s-4) var(--s-5);
  }

  .extras {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-3) var(--s-4);
  }
</style>
