<script lang="ts">
  // One card of the About tab. Every card shares the same panel, heading, hint and action row, so
  // the identity card and the sections below it read as one family.
  import type { Snippet } from "svelte";
  import { Panel } from "$lib/ui";

  let {
    title,
    hint,
    header,
    actions,
  }: {
    title?: string;
    hint?: string;
    /** Replaces the plain title and hint (the identity card uses it for the app mark). */
    header?: Snippet;
    actions: Snippet;
  } = $props();
</script>

<Panel padding="lg">
  {#if header}
    {@render header()}
  {:else}
    <h2 class="display-lg">{title}</h2>
    {#if hint}<p class="hint text-soft">{hint}</p>{/if}
  {/if}
  <div class="actions">{@render actions()}</div>
</Panel>

<style>
  .hint {
    margin-top: var(--s-1);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--s-3);
    margin-top: var(--s-5);
  }
</style>
