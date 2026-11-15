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

<!-- The frame carries the caller's shape (radius, fill, padding) and clips the scrollbar to it;
     the viewport inside is what scrolls. Edge markers are drawn on the frame, above the content. -->
<div
  class={["frame", orientation, moreBefore && "more-before", moreAfter && "more-after", className]}
  style:max-height={maxHeight}
  {style}
  {...rest}
>
  <!-- Focusable only while scrollable and named, so keyboard users can scroll it. -->
  <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
  <div
    bind:this={viewport}
    class={["scroll-area", orientation]}
    role={scrollable && label ? "region" : undefined}
    aria-label={scrollable && label ? label : undefined}
    tabindex={scrollable && label ? 0 : undefined}
    onscroll={measure}
  >
    {@render children()}
  </div>
</div>

<style>
  .frame {
    position: relative;
    display: grid;
    grid-template: minmax(0, 1fr) / minmax(0, 1fr);
    min-width: 0;
    min-height: 0;
    overflow: hidden;
  }

  .scroll-area {
    min-width: 0;
    min-height: 0;
    scrollbar-gutter: stable;
    overscroll-behavior: contain;
  }

  .scroll-area.vertical {
    overflow-y: auto;
    overflow-x: hidden;
  }

  .scroll-area.horizontal {
    overflow-x: auto;
    overflow-y: hidden;
  }

  .scroll-area.both {
    overflow: auto;
  }

  /* Flat edge markers show that there is more content in that direction. They sit on the frame,
   * inset from its corners, so they stay straight and are never covered by the content. */
  .frame.vertical::before,
  .frame.vertical::after {
    content: "";
    position: absolute;
    inset-inline: var(--s-4);
    z-index: 1;
    height: var(--marker-size);
    border-radius: var(--r-pill);
    background: var(--accent);
    opacity: 0;
    pointer-events: none;
    transition: opacity var(--dur-2) var(--ease-out);
    --marker-size: 3px;
  }

  .frame.vertical::before {
    top: 0;
  }

  .frame.vertical::after {
    bottom: 0;
  }

  .frame.more-before::before,
  .frame.more-after::after {
    opacity: 1;
  }

  /* The focus ring is drawn by the frame: the viewport's own ring would be clipped. */
  .scroll-area:focus-visible {
    outline: none;
    box-shadow: none;
  }

  .frame:has(> .scroll-area:focus-visible) {
    box-shadow: var(--focus-ring);
  }
</style>
