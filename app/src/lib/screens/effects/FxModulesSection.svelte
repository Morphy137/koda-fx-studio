<script lang="ts">
  // The FX chain of the active voice: only the effects in use (in chain order), an "Add effect"
  // panel for the rest, and the edit-then-save controls of the voice (Save, Revert, Save as new).
  // Shows a non-blocking hint whenever Master FX is bypassed and a latency note when auto-tune and
  // pitch stack.
  import { characters, chain, characterEntryLabel } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Button, Callout, Chip, EmptyState, staggerIn, tooltip } from "$lib/ui";
  import AddEffectSheet from "./AddEffectSheet.svelte";
  import { characterDialog } from "./character-dialog.svelte";
  import { revertActiveCharacter, saveActiveCharacter } from "./character-actions";
  import { fxChainView } from "./fx-chain.svelte";
  import FxModuleCard from "./FxModuleCard.svelte";

  const headingId = $props.id();
  const AUTOTUNE_MODULE = "fx_autotune";
  const PITCH_MODULE = "fx_pitch";
  const CLEAN_VOICE_ID = "none";

  let addOpen = $state(false);

  const enabledIds = $derived(
    chain.fxModules.filter((module) => chain.moduleEnabled(module.id) === true).map((module) => module.id),
  );
  const visibleModules = $derived(
    chain.fxModules.filter((module) => fxChainView.isShown(module.id) || enabledIds.includes(module.id)),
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
    <Button size="sm" variant="soft" hue="accent" icon="plus" onclick={() => (addOpen = true)}>
      {t("effects.modules.add")}
    </Button>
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
    <div class="grid">
      {#each visibleModules as module, index (module.id)}
        <div class="cell" id="fx-module-{module.id}" use:staggerIn={{ index, step: 35 }}>
          <FxModuleCard {module} masterEnabled={chain.fxEnabled} onremove={() => fxChainView.remove(module.id)} />
        </div>
      {/each}
    </div>
  {/if}
</section>

<AddEffectSheet bind:open={addOpen} />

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

  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(380px, 1fr));
    gap: var(--s-4);
    align-items: start;
  }

  .cell {
    min-width: 0;
  }

  @media (max-width: 520px) {
    .grid {
      grid-template-columns: minmax(0, 1fr);
    }
  }
</style>
