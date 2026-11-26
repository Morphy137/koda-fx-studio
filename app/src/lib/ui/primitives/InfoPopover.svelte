<script lang="ts">
  // The one pattern for an info button's description: a Popover whose content is the informational
  // Callout. The popover chrome is made transparent so the callout is the only visible surface. It uses
  // the dark ink fill, never a hue, so it stands apart from the coloured components it opens over.
  import type { Snippet } from "svelte";
  import type { Anchor } from "../layer/floating";
  import type { Placement } from "../layer/position";
  import { hueStyle } from "../hue";
  import Callout from "./Callout.svelte";
  import Popover from "./Popover.svelte";

  interface Props {
    open?: boolean;
    anchor: Anchor | null;
    placement?: Placement;
    /** Accessible name of the dialog. */
    label: string;
    /** Heading of the callout. */
    title: string;
    children: Snippet;
  }

  let { open = $bindable(false), anchor, placement = "bottom-end", label, title, children }: Props = $props();
</script>

<Popover bind:open {anchor} {placement} arrow {label} class="info-popover" style={hueStyle("ink")}>
  <Callout variant="ink" icon="info" {title} class="info-callout">{@render children()}</Callout>
</Popover>

<style>
  /* The popover element is portalled out of this component, hence :global; the selectors out-rank Popover's own. */
  :global(div.popover.info-popover) {
    width: max-content;
    max-width: min(320px, calc(100vw - var(--s-5)));
    padding: 0;
    background: transparent;
    box-shadow: none;
  }

  :global(div.popover.info-popover > .arrow) {
    background: var(--c);
  }

  :global(.info-callout) {
    box-shadow: 0 var(--lift-2) 0 var(--c-deep);
  }
</style>
