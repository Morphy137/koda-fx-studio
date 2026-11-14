<script lang="ts">
  // A big square transport key in the reference's style (the Record / Play / Stop squares): a flat
  // coloured block on a hard shadow with its caption underneath.
  import type { HTMLButtonAttributes } from "svelte/elements";
  import { Icon, Spinner, hueStyle, press, type Hue, type IconName } from "$lib/ui";

  interface Props extends Omit<HTMLButtonAttributes, "children"> {
    icon: IconName;
    hue: Hue;
    caption: string;
    /** Shows a spinner instead of the icon and ignores clicks. */
    loading?: boolean;
    /** Toggle state for switches such as mute. */
    pressed?: boolean;
  }

  const ICON_SIZE = 44;
  const SPINNER_SIZE = 36;

  let { icon, hue, caption, loading = false, pressed, onclick, class: className, style, ...rest }: Props = $props();
</script>

<button
  type="button"
  class={["transport", className]}
  style="{hueStyle(hue)}{style ?? ''}"
  aria-pressed={pressed}
  aria-busy={loading || undefined}
  onclick={(event) => {
    if (!loading) onclick?.(event);
  }}
  use:press
  {...rest}
>
  <span class="face slab">
    {#key icon}
      <span class="glyph">
        {#if loading}<Spinner size={SPINNER_SIZE} />{:else}<Icon name={icon} size={ICON_SIZE} />{/if}
      </span>
    {/key}
  </span>
  <span class="caption display-sm">{caption}</span>
</button>

<style>
  .transport {
    display: grid;
    justify-items: center;
    gap: var(--s-3);
    padding: 0;
    border-radius: var(--r-xl);
  }

  .face {
    display: grid;
    place-items: center;
    width: 96px;
    height: 96px;
    border-radius: var(--r-xl);
    background: var(--c);
    color: var(--on-c);
    --lift: var(--lift-3);
  }

  .transport[data-pressed="true"] .face {
    --push: 1;
  }

  .transport:focus-visible {
    box-shadow: none;
  }

  .transport:focus-visible .face {
    box-shadow:
      var(--focus-ring),
      0 calc((1 - var(--push)) * var(--lift)) 0 var(--c-deep);
  }

  .glyph {
    display: grid;
    animation: glyph-in var(--dur-3) var(--ease-spring);
  }

  .caption {
    padding-top: 1px;
    color: var(--ink);
    font-size: var(--fs-md);
    letter-spacing: 0.08em;
  }

  @keyframes glyph-in {
    from {
      opacity: 0;
      transform: scale(0.5) rotate(-25deg);
    }
  }
</style>
