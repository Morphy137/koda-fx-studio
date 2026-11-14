<script lang="ts">
  import type { Snippet } from "svelte";
  import type { HTMLAttributes } from "svelte/elements";

  interface Props extends Omit<HTMLAttributes<HTMLDivElement>, "children"> {
    orientation?: "vertical" | "horizontal" | "both";
    /** Any CSS length; the area scrolls when its content is taller. */
    maxHeight?: string;
    /** Accessible name; makes a scrollable area keyboard-focusable as a region. */
    label?: string;
    viewport?: HTMLDivElement;
    children: Snippet;
  }

  let {
    orientation = "vertical",
    maxHeight,
    label,
    viewport = $bindable(),
    class: className,
    style,
    children,
    ...rest
  }: Props = $props();

  let scrollable = $state(false);
  let moreBefore = $state(false);
  let moreAfter = $state(false);

  function measure() {
    if (!viewport) return;
    const vertical = orientation !== "horizontal";
    const size = vertical ? viewport.clientHeight : viewport.clientWidth;
    const total = vertical ? viewport.scrollHeight : viewport.scrollWidth;
    const offset = vertical ? viewport.scrollTop : viewport.scrollLeft;
    scrollable = total > size + 1;
    moreBefore = offset > 1;
    moreAfter = offset + size < total - 1;
  }

  $effect(() => {
    if (!viewport) return;
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(viewport);
    for (const child of Array.from(viewport.children)) observer.observe(child);
    return () => observer.disconnect();
  });
</script>

<!-- Focusable only while scrollable and named, so keyboard users can scroll it. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<div
  bind:this={viewport}
  class={["scroll-area", orientation, moreBefore && "more-before", moreAfter && "more-after", className]}
  role={scrollable && label ? "region" : undefined}
  aria-label={scrollable && label ? label : undefined}
  tabindex={scrollable && label ? 0 : undefined}
  style:max-height={maxHeight}
  {style}
  onscroll={measure}
  {...rest}
>
  {@render children()}
</div>

<style>
  .scroll-area {
    position: relative;
    min-height: 0;
    scrollbar-gutter: stable;
    overscroll-behavior: contain;
  }

  .vertical {
    overflow-y: auto;
    overflow-x: hidden;
  }

  .horizontal {
    overflow-x: auto;
    overflow-y: hidden;
  }

  .both {
    overflow: auto;
  }

  /* Flat edge markers show that there is more content in that direction. */
  .vertical.more-before {
    box-shadow: inset 0 3px 0 var(--accent);
  }

  .vertical.more-after {
    box-shadow: inset 0 -3px 0 var(--accent);
  }

  .vertical.more-before.more-after {
    box-shadow:
      inset 0 3px 0 var(--accent),
      inset 0 -3px 0 var(--accent);
  }

  .scroll-area:focus-visible {
    border-radius: var(--r-md);
  }
</style>
