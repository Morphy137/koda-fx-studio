<script lang="ts">
  // The panel of the selected module: wraps ModulePanel with Voice's bypassed badge and
  // info/reset/remove/ModuleSwitch actions, then the module's own layout and an Advanced fold
  // with the rest of its parameters. A bypassed module stays editable but looks muted.
  import { chain, moduleLabel, moduleVisual } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Badge, IconButton, ModulePanel } from "$lib/ui";
  import AdvancedParams from "./controls/AdvancedParams.svelte";
  import ModuleSwitch from "./controls/ModuleSwitch.svelte";
  import CompressorEditor from "./editors/CompressorEditor.svelte";
  import DeesserEditor from "./editors/DeesserEditor.svelte";
  import DenoiseEditor from "./editors/DenoiseEditor.svelte";
  import EchoCancelEditor from "./editors/EchoCancelEditor.svelte";
  import GainEditor from "./editors/GainEditor.svelte";
  import GateEditor from "./editors/GateEditor.svelte";
  import LimiterEditor from "./editors/LimiterEditor.svelte";
  import { ESSENTIAL_IDS } from "./editors/param-ids";
  import SaturationEditor from "./editors/SaturationEditor.svelte";
  import EqEditor from "./eq/EqEditor.svelte";
  import { removeModule, resetModule, switchModule } from "./module-actions";
  import { moduleInfo } from "./ModuleInfoModal.svelte";
  import { controlHue, ECHO_MODULE, INPUT_MODULE, isRemovableModule, OUTPUT_MODULE } from "./modules";

  interface Props {
    moduleId: string;
  }

  const EQ_MODULE = "eq";

  let { moduleId }: Props = $props();

  const visual = $derived(moduleVisual(moduleId));
  const bypassed = $derived(chain.moduleEnabled(moduleId) === false);
</script>

<ModulePanel
  title={moduleLabel(moduleId)}
  icon={visual.icon}
  hue={visual.hue}
  muted={bypassed}
  headingLevel={2}
>
  {#snippet badge()}
    {#if bypassed}<Badge hue="ink" size="sm">{t("voice.editor.bypassed")}</Badge>{/if}
  {/snippet}

  {#snippet actions()}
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
  {/snippet}

  {#if moduleId === INPUT_MODULE || moduleId === OUTPUT_MODULE}
    <GainEditor {moduleId} />
  {:else if moduleId === ECHO_MODULE}
    <EchoCancelEditor />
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
</ModulePanel>
