<script lang="ts">
  // The panel of the selected module: its colour as a header band with the icon, name, reset and
  // on/off switch, then the module's own layout and an Advanced fold with the rest of its
  // parameters. A bypassed module stays editable but looks muted.
  import { chain, moduleLabel, moduleVisual } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Badge, Icon, IconButton, hueStyle } from "$lib/ui";
  import AdvancedParams from "./controls/AdvancedParams.svelte";
  import ModuleSwitch from "./controls/ModuleSwitch.svelte";
  import CompressorEditor from "./editors/CompressorEditor.svelte";
  import DeesserEditor from "./editors/DeesserEditor.svelte";
  import DenoiseEditor from "./editors/DenoiseEditor.svelte";
  import GainEditor from "./editors/GainEditor.svelte";
  import GateEditor from "./editors/GateEditor.svelte";
  import LimiterEditor from "./editors/LimiterEditor.svelte";
  import { ESSENTIAL_IDS } from "./editors/param-ids";
  import SaturationEditor from "./editors/SaturationEditor.svelte";
  import EqEditor from "./eq/EqEditor.svelte";
  import { removeModule, resetModule, switchModule } from "./module-actions";
  import { moduleInfo } from "./ModuleInfoModal.svelte";
  import { controlHue, INPUT_MODULE, isRemovableModule, OUTPUT_MODULE } from "./modules";

  interface Props {
    moduleId: string;
  }

  const ICON_SIZE = 28;
  const EQ_MODULE = "eq";

  let { moduleId }: Props = $props();

  const titleId = $props.id();
  const visual = $derived(moduleVisual(moduleId));
  const bypassed = $derived(chain.moduleEnabled(moduleId) === false);
</script>

<section class="editor" style={hueStyle(visual.hue)} aria-labelledby={titleId}>
  <header class="band">
    <span class="mark" aria-hidden="true"><Icon name={visual.icon} size={ICON_SIZE} /></span>
    <h2 id={titleId} class="display">{moduleLabel(moduleId)}</h2>
    {#if bypassed}<Badge hue="ink" size="sm">{t("voice.editor.bypassed")}</Badge>{/if}
    <span class="spacer"></span>
    <IconButton
      icon="info"
      variant="solid"
      hue="ink"
      size="sm"
      label={t("voice.editor.info")}
      onclick={() => moduleInfo.show(moduleId)}
    />
    <IconButton
      icon="refresh"
      variant="solid"
      hue="ink"
      size="sm"
      label={t("voice.editor.reset")}
      onclick={() => resetModule(moduleId)}
    />
    {#if isRemovableModule(moduleId)}
      <IconButton
        icon="trash"
        variant="solid"
        hue="ink"
        size="sm"
        label={t("voice.editor.remove")}
        onclick={() => removeModule(moduleId)}
      />
    {/if}
    <ModuleSwitch {moduleId} onchange={(on) => switchModule(moduleId, on)} />
  </header>

  <div class={["body", bypassed && "bypassed"]}>
    {#if moduleId === INPUT_MODULE || moduleId === OUTPUT_MODULE}
      <GainEditor {moduleId} />
    {:else if moduleId === "denoise"}
      <DenoiseEditor />
    {:else if moduleId === "gate"}
      <GateEditor />
    {:else if moduleId === EQ_MODULE}
      <EqEditor />
    {:else if moduleId === "compressor"}
      <CompressorEditor />
    {:else if moduleId === "deesser"}
      <DeesserEditor />
    {:else if moduleId === "saturation"}
      <SaturationEditor />
    {:else if moduleId === "limiter"}
      <LimiterEditor />
    {/if}
    {#if moduleId !== EQ_MODULE}
      <AdvancedParams
        {moduleId}
        exclude={ESSENTIAL_IDS[moduleId] ?? []}
        hue={controlHue(visual.hue)}
        uiHue={visual.hue}
      />
    {/if}
  </div>
</section>

<style>
  .editor {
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
    padding: var(--s-3) var(--s-5);
    background: var(--c);
    color: var(--on-c);
  }

  .mark {
    display: grid;
    flex: none;
    place-items: center;
  }

  h2 {
    min-width: 0;
    padding-top: 0.2em;
    overflow: hidden;
    font-size: var(--fs-xl);
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .spacer {
    flex: 1;
  }

  .body {
    display: grid;
    gap: var(--s-5);
    padding: var(--s-5);
    transition:
      opacity var(--dur-3) var(--ease-out),
      filter var(--dur-3) var(--ease-out);
  }

  /* A bypassed module is still editable, just visibly asleep. */
  .bypassed {
    opacity: 0.6;
    filter: saturate(0.5);
  }
</style>
