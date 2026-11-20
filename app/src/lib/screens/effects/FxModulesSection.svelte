<script lang="ts">
  // The FX chain of the active voice: compact tiles in a CardGrid for effects in use (with a
  // quiet "Add effect" tail tile), a single bounded editor panel below for the selected module,
  // and the edit-then-save controls of the voice (Save, Revert, Save as new). Shows a non-blocking
  // hint whenever Master FX is bypassed and a latency note when auto-tune and pitch stack.
  import { characters, chain, characterEntryLabel, moduleDescription, moduleLabel, moduleVisual } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import ModuleSwitch from "$lib/screens/voice/controls/ModuleSwitch.svelte";
  import {
    Button,
    Callout,
    CardGrid,
    CardTile,
    Chip,
    EmptyState,
    expandSlide,
    fade,
    flyIn,
    tokenMs,
    tooltip,
  } from "$lib/ui";
  import EffectsMarketModal from "./EffectsMarketModal.svelte";
  import { characterDialog } from "./character-dialog.svelte";
  import { revertActiveCharacter, saveActiveCharacter } from "./character-actions";
  import { fxChainView } from "./fx-chain.svelte";
  import FxModuleCard from "./FxModuleCard.svelte";

  const headingId = $props.id();
  const AUTOTUNE_MODULE = "fx_autotune";
  const PITCH_MODULE = "fx_pitch";
  const CLEAN_VOICE_ID = "none";
  const EXPAND_OFFSET_PX = -8;
  const SWITCH_OFFSET_PX = 8;

  let addOpen = $state(false);

  const enabledIds = $derived(
    chain.fxModules.filter((module) => chain.moduleEnabled(module.id) === true).map((module) => module.id),
  );
  const visibleModules = $derived(
    chain.fxModules.filter(
      (module) =>
        fxChainView.isShown(module.id) ||
        (module.id !== fxChainView.auditionId && enabledIds.includes(module.id)),
    ),
  );
  const selectedModule = $derived(
    fxChainView.selectedId ? visibleModules.find((module) => module.id === fxChainView.selectedId) ?? null : null,
  );
  const activeEntry = $derived(chain.activeCharacter ? characters.find(chain.activeCharacter) : undefined);
  const activeName = $derived(activeEntry ? characterEntryLabel(activeEntry) : "");
  const canSaveOver = $derived(chain.activeCharacter !== null && chain.activeCharacter !== CLEAN_VOICE_ID);

  /** Both PSOLA-based modules add 40 ms, so with both active the voice is delayed twice. */
  const doubledLatency = $derived(
    chain.fxEnabled &&
      chain.moduleEnabled(AUTOTUNE_MODULE) === true &&
      chain.moduleEnabled(PITCH_MODULE) === true,
  );

  $effect(() => {
    fxChainView.sync(enabledIds, chain.voiceRevision);
  });
</script>

<section class="section" aria-labelledby={headingId}>
  <header class="head">
    <h2 id={headingId} class="display">{t("effects.modules.title")}</h2>
    {#if chain.characterModified}
      <span use:tooltip={t("effects.characters.modified_hint", { name: activeName })}>
        <Chip hue="accent" icon="pencil">{t("effects.characters.modified")}</Chip>
      </span>
    {/if}
    <span class="spacer"></span>
    {#if chain.characterModified}
      <div class="voice-actions">
        {#if canSaveOver}
          <Button size="sm" icon="save" onclick={() => void saveActiveCharacter()}>
            {t("effects.characters.save_changes")}
          </Button>
          <Button size="sm" variant="soft" hue="neutral" icon="refresh" onclick={() => void revertActiveCharacter()}>
            {t("effects.characters.revert")}
          </Button>
        {/if}
        <Button
          size="sm"
          variant="soft"
          hue={canSaveOver ? "neutral" : "accent"}
          icon="plus"
          onclick={() => characterDialog.openSave()}
        >
          {t("effects.characters.save_as_new")}
        </Button>
      </div>
    {/if}
    {#if visibleModules.length === 0}
      <Button size="sm" variant="soft" hue="accent" icon="plus" onclick={() => (addOpen = true)}>
        {t("effects.modules.add")}
      </Button>
    {/if}
  </header>

  {#if !chain.fxEnabled}
    <Callout variant="warn" icon="warning">{t("effects.modules.master_bypassed_hint")}</Callout>
  {/if}

  {#if doubledLatency}
    <Callout variant="warn" icon="warning">{t("effects.modules.latency_warning")}</Callout>
  {/if}

  {#if visibleModules.length === 0}
    <EmptyState icon="wand" title={t("effects.modules.empty_title")} description={t("effects.modules.empty_description")}>
      {#snippet action()}
        <Button icon="plus" onclick={() => (addOpen = true)}>{t("effects.modules.add")}</Button>
      {/snippet}
    </EmptyState>
  {:else}
    <CardGrid items={visibleModules} label={t("effects.modules.title")}>
      {#snippet item(module)}
        {@const visual = moduleVisual(module.id)}
        {@const moduleOn = chain.moduleEnabled(module.id) !== false}
        {@const selected = fxChainView.selectedId === module.id}
        <CardTile
          id="fx-module-{module.id}"
          name={moduleLabel(module.id)}
          icon={visual.icon}
          hue={visual.hue}
          hint={moduleDescription(module.id)}
          {selected}
          muted={!chain.fxEnabled || !moduleOn}
          aria-expanded={selected}
          aria-controls={selected ? "fx-module-editor" : undefined}
          onclick={() => fxChainView.select(module.id)}
        >
          {#snippet trailing()}
            <ModuleSwitch moduleId={module.id} size="sm" />
          {/snippet}
        </CardTile>
      {/snippet}
      {#snippet tail()}
        <CardTile quiet icon="plus" name={t("effects.modules.add")} onclick={() => (addOpen = true)} />
      {/snippet}
    </CardGrid>

    {#if selectedModule}
      <div
        id="fx-module-editor"
        class="editor-stage"
        transition:expandSlide={{ y: EXPAND_OFFSET_PX }}
      >
        {#key selectedModule.id}
          <div
            class="editor-slot"
            in:flyIn={{ y: SWITCH_OFFSET_PX, duration: tokenMs("--dur-2"), delay: tokenMs("--dur-1") }}
            out:fade={{ duration: tokenMs("--dur-1") }}
          >
            <FxModuleCard
              module={selectedModule}
              masterEnabled={chain.fxEnabled}
              onremove={() => fxChainView.remove(selectedModule.id)}
              onclose={() => fxChainView.close()}
            />
          </div>
        {/key}
      </div>
    {/if}
  {/if}
</section>

<EffectsMarketModal bind:open={addOpen} />

<style>
  .section {
    display: grid;
    gap: var(--s-3);
  }

  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-3);
  }

  .spacer {
    flex: 1;
  }

  .voice-actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-2);
  }

  .editor-stage {
    display: grid;
    max-inline-size: 560px;
    width: 100%;
    min-inline-size: 0;
  }

  .editor-slot {
    grid-area: 1 / 1;
    min-inline-size: 0;
    padding-bottom: var(--lift-2);
  }
</style>
