<script lang="ts">
  // A wrapping row of knobs.
  import type { Snippet } from "svelte";

  interface Props {
    children: Snippet;
  }

  let { children }: Props = $props();
</script>

<div class="knobs">{@render children()}</div>

<style>
  .knobs {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-start;
    gap: var(--s-4) var(--s-5);
  }
</style>
