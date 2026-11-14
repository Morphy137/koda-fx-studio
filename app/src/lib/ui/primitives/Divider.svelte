<script lang="ts">
  import type { HTMLAttributes } from "svelte/elements";

  interface Props extends Omit<HTMLAttributes<HTMLDivElement>, "children"> {
    orientation?: "horizontal" | "vertical";
    /** Leaves a gap at both ends. */
    inset?: boolean;
  }

  let { orientation = "horizontal", inset = false, class: className, ...rest }: Props = $props();
</script>

<div
  role="separator"
  aria-orientation={orientation}
  class={["divider", orientation, inset && "inset", className]}
  {...rest}
></div>

<style>
  .divider {
    flex: none;
    border-radius: var(--r-pill);
    background: var(--line);
  }

  .horizontal {
    width: 100%;
    height: 3px;
  }

  .vertical {
    align-self: stretch;
    width: 3px;
    min-height: 1em;
  }

  .horizontal.inset {
    width: calc(100% - var(--s-5));
    margin-inline: auto;
  }

  .vertical.inset {
    margin-block: var(--s-2);
  }
</style>
