<script lang="ts">
  // Expanded editor panel for a single FX module: wraps ModulePanel with reset, remove,
  // ModuleSwitch and close actions, delegating body controls to FxModuleControls.
  import { chain, moduleLabel, moduleVisual, type ModuleView } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import ModuleSwitch from "$lib/screens/voice/controls/ModuleSwitch.svelte";
  import { IconButton, ModulePanel } from "$lib/ui";
  import { fxChainView } from "./fx-chain.svelte";
  import FxModuleControls from "./FxModuleControls.svelte";

  interface Props {
    module: ModuleView;
    masterEnabled: boolean;
    /** Disables the module and hides its tile. */
    onremove: () => void;
    /** Closes the expanded editor panel without disabling the module. */
    onclose: () => void;
  }

  let { module, masterEnabled, onremove, onclose }: Props = $props();

  const visual = $derived(moduleVisual(module.id));
  const moduleOn = $derived(chain.moduleEnabled(module.id) !== false);
  const visuallyMuted = $derived(!masterEnabled || !moduleOn);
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
      onclick={() => fxChainView.resetModule(module)}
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

  <FxModuleControls {module} />
</ModulePanel>
