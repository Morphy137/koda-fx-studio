<script lang="ts">
  // A collapsible section of the Device screen: a title and a one-line summary stay visible while it
  // is folded. Whether it is open is remembered in the UI preferences, per section.
  import type { Snippet } from "svelte";
  import { preferences } from "$lib/audio";
  import { Collapsible, Icon, type IconName } from "$lib/ui";

  interface Props {
    /** Stable key the open state is stored under. */
    id: string;
    title: string;
    icon: IconName;
    /** Optional one-line detail shown beside the title while folded. */
    summary?: string;
    children: Snippet;
  }

  const ICON_SIZE = 22;

  let { id, title, icon, summary, children }: Props = $props();

  const open = $derived(preferences.isDeviceSectionOpen(id));
</script>

<Collapsible variant="card" {open} onchange={(next) => preferences.setDeviceSectionOpen(id, next)}>
  {#snippet trigger()}
    <span class="head">
      <Icon name={icon} size={ICON_SIZE} />
      <span class="display">{title}</span>
      {#if summary}<span class="summary">{summary}</span>{/if}
    </span>
  {/snippet}
  {@render children()}
</Collapsible>

<style>
  .head {
    display: flex;
    flex: 1;
    flex-wrap: wrap;
    align-items: center;
    column-gap: var(--s-3);
    row-gap: var(--s-1);
    min-width: 0;
    text-align: start;
  }

  .summary {
    flex: 1 1 8rem;
    min-width: 0;
    color: var(--ink-soft);
    font-size: var(--fs-sm);
    overflow-wrap: anywhere;
  }
</style>
