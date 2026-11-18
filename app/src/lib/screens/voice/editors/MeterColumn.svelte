<script lang="ts">
  // A meter with its short caption underneath.
  import type { Snippet } from "svelte";

  interface Props {
    caption: string;
    children: Snippet;
  }

  let { caption, children }: Props = $props();
</script>

<div class="column">
  {@render children()}
  <span class="caption display-sm">{caption}</span>
</div>

<style>
  .column {
    display: grid;
    justify-items: center;
    gap: var(--s-2);
  }

  .caption {
    font-size: var(--fs-xs);
    color: var(--ink-soft);
  }
</style>
