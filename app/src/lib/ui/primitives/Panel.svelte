<script lang="ts">
  import type { Snippet } from "svelte";
  import type { HTMLAttributes } from "svelte/elements";
  import { hueStyle, type Hue } from "../hue";
  import { hoverLift } from "../motion";

  type Tone = "surface" | "surface-2" | "sunken" | Hue;
  type Padding = "none" | "sm" | "md" | "lg";

  interface Props extends Omit<HTMLAttributes<HTMLElement>, "children"> {
    /** Fill of the whole block. */
    tone?: Tone;
    /** Colour of the header band (only drawn when `header` is given). */
    band?: Hue;
    padding?: Padding;
    /** Lifts on hover; use with onclick for clickable cards. */
    interactive?: boolean;
    header?: Snippet;
    footer?: Snippet;
    children?: Snippet;
  }

  const NEUTRAL_TONES: string[] = ["surface", "surface-2", "sunken"];

  let {
    tone = "surface",
    band,
    padding = "md",
    interactive = false,
    class: className,
    style,
    header,
    footer,
    children,
    ...rest
  }: Props = $props();

  const neutral = $derived(NEUTRAL_TONES.includes(tone));
  const toneStyle = $derived(neutral ? "" : hueStyle(tone as Hue));
</script>

<section
  class={["panel", `pad-${padding}`, interactive && "liftable interactive", className]}
  data-tone={neutral ? tone : "hue"}
  style="{toneStyle}{style ?? ''}"
  use:hoverLift
  {...rest}
>
  {#if header}
    <header class={["header", band && "banded"]} style={band ? hueStyle(band) : undefined}>
      {@render header()}
    </header>
  {/if}
  {#if children}
    <div class="body">{@render children()}</div>
  {/if}
  {#if footer}
    <footer class="footer">{@render footer()}</footer>
  {/if}
</section>

<style>
  .panel {
    /* On another panel a plain panel takes that panel's contrasting tone (--nested-fill). */
    --fill: var(--nested-fill, var(--surface));
    --text: var(--ink);
    --edge: var(--shadow-color);
    --pad: var(--s-4);
    position: relative;
    border-radius: var(--r-xl);
    background: var(--fill);
    color: var(--text);
    box-shadow: 0 var(--lift-2) 0 var(--edge);
    overflow: hidden;
    min-width: 0;
  }

  /* Fill for cards placed on this panel: one tone away, so their sides stay visible. It is set
   * on the panel's parts, not on the panel, so the panel itself still reads its parent's value. */
  .panel > :global(*) {
    --nested-fill: var(--surface-2);
  }

  .panel[data-tone="surface-2"] {
    --fill: var(--surface-2);
  }

  .panel[data-tone="surface-2"] > :global(*),
  .panel :global(.panel[data-tone="surface"] > *) {
    --nested-fill: var(--surface);
  }

  .panel[data-tone="sunken"] {
    --fill: var(--sunken);
    --text: var(--on-sunken);
  }

  .panel[data-tone="hue"] {
    --fill: var(--c);
    --text: var(--on-c);
    --edge: var(--c-deep);
  }

  .pad-none {
    --pad: 0px;
  }

  .pad-sm {
    --pad: var(--s-3);
  }

  .pad-lg {
    --pad: var(--s-5);
  }

  .interactive {
    cursor: pointer;
  }

  .header {
    padding: var(--s-3) var(--pad);
    font-family: var(--font-display);
    font-stretch: var(--display-stretch);
    font-size: var(--fs-lg);
    font-weight: 700;
    letter-spacing: var(--display-tracking);
    text-transform: uppercase;
  }

  .header.banded {
    background: var(--c);
    color: var(--on-c);
  }

  .body {
    padding: var(--pad);
  }

  .footer {
    padding: var(--s-3) var(--pad);
  }
</style>
