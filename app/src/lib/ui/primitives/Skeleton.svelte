<script lang="ts">
  import type { HTMLAttributes } from "svelte/elements";

  interface Props extends Omit<HTMLAttributes<HTMLDivElement>, "children"> {
    /** Any CSS length. */
    width?: string;
    height?: string;
    radius?: string;
    /** Round placeholder using `height` (or `width`) as the diameter. */
    circle?: boolean;
  }

  const DEFAULT_HEIGHT = "1em";

  let {
    width = "100%",
    height = DEFAULT_HEIGHT,
    radius,
    circle = false,
    class: className,
    style,
    ...rest
  }: Props = $props();

  const diameter = $derived(circle ? (height === DEFAULT_HEIGHT ? width : height) : null);
</script>

<div
  class={["skeleton", className]}
  aria-hidden="true"
  style:width={diameter ?? width}
  style:height={diameter ?? height}
  style:border-radius={circle ? "var(--r-pill)" : radius}
  {style}
  {...rest}
></div>

<style>
  .skeleton {
    border-radius: var(--r-sm);
    background: var(--surface-2);
    animation: ui-pulse var(--dur-loop) var(--ease-in-out) infinite;
  }
</style>
