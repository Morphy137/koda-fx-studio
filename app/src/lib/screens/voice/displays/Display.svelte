<script lang="ts">
  // A dark "sunken" display panel, the home of scopes, curves and meters, with an optional
  // caption in the display face.
  import type { Snippet } from "svelte";
  import type { HTMLAttributes } from "svelte/elements";

  interface Props extends Omit<HTMLAttributes<HTMLElement>, "children"> {
    caption?: string;
    /** Content aligned to the end of the caption row (a lamp, a readout). */
    aside?: Snippet;
    children: Snippet;
  }

  let { caption, aside, children, class: className, ...rest }: Props = $props();
</script>

<section class={["display-panel", className]} {...rest}>
  {#if caption || aside}
    <header class="head">
      {#if caption}<h3 class="caption">{caption}</h3>{/if}
      {#if aside}<div class="aside">{@render aside()}</div>{/if}
    </header>
  {/if}
  {@render children()}
</section>

<style>
  .display-panel {
    display: grid;
    gap: var(--s-2);
    min-width: 0;
    padding: var(--s-3) var(--s-4);
    border-radius: var(--r-lg);
    background: var(--sunken);
    color: var(--on-sunken);
  }

  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--s-3);
    min-height: 24px;
  }

  .caption {
    font-family: var(--font-display);
    font-stretch: var(--display-stretch);
    font-size: var(--fs-sm);
    font-weight: 700;
    letter-spacing: var(--display-tracking);
    text-transform: uppercase;
    color: var(--on-sunken-soft);
  }

  .aside {
    display: flex;
    align-items: center;
    gap: var(--s-2);
  }
</style>
