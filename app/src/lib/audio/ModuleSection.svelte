<script lang="ts">
  import type { Snippet } from "svelte";
  import { t } from "$lib/i18n/index.svelte";

  interface Props {
    moduleId: string;
    title: string;
    /** Switch state; null for modules that cannot be switched off. */
    enabled: boolean | null;
    ontoggle: (enabled: boolean) => void;
    /** Compact status (meters) shown in the header, also while collapsed. */
    summary?: Snippet;
    children: Snippet;
  }

  let { moduleId, title, enabled, ontoggle, summary, children }: Props = $props();

  let expanded = $state(false);

  const bodyId = $derived(`module-body-${moduleId}`);
  const switchId = $derived(`module-switch-${moduleId}`);
</script>

<section class="module" class:off={enabled === false}>
  <header>
    <button
      type="button"
      class="toggle-body"
      aria-expanded={expanded}
      aria-controls={bodyId}
      onclick={() => (expanded = !expanded)}
    >
      <span class="chevron" aria-hidden="true">{expanded ? "▾" : "▸"}</span>
      <span class="title">{title}</span>
      <span class="visually-hidden">{expanded ? t("audio.chain.collapse") : t("audio.chain.expand")}</span>
    </button>
    {#if summary}
      <div class="summary">{@render summary()}</div>
    {/if}
    {#if enabled !== null}
      <label class="switch" for={switchId}>
        <input
          id={switchId}
          type="checkbox"
          role="switch"
          aria-label={t("audio.chain.module_on", { module: title })}
          checked={enabled}
          onchange={(event) => ontoggle(event.currentTarget.checked)}
        />
        <span aria-hidden="true">{t("audio.chain.on")}</span>
      </label>
    {/if}
  </header>
  {#if expanded}
    <div class="body" id={bodyId}>
      {@render children()}
    </div>
  {/if}
</section>

<style>
  .module {
    border: 1px solid #2a2d38;
    border-radius: 8px;
    background: var(--bg);
  }

  .module.off .title {
    color: var(--muted);
  }

  header {
    display: grid;
    grid-template-columns: 11rem 1fr auto;
    align-items: center;
    gap: 0.75rem;
    padding: 0.4rem 0.6rem;
  }

  .module button.toggle-body {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    background: transparent;
    border: none;
    padding: 0.2rem 0;
    color: var(--text);
    font-weight: 600;
    text-align: left;
  }

  .chevron {
    width: 1rem;
    color: var(--muted);
  }

  .summary {
    min-width: 0;
  }

  .switch {
    display: flex;
    align-items: center;
    gap: 0.4rem;
    font-size: 0.85rem;
    color: var(--muted);
  }

  .body {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    padding: 0.5rem 0.75rem 0.75rem;
    border-top: 1px solid #2a2d38;
  }

  .visually-hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
</style>
