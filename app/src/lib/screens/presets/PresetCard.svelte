<script lang="ts">
  // A preset as a large coloured card: its icon, its name and, on hover or keyboard focus, a
  // one-line hint. The active preset is raised and checked; applying plays a short bounce.
  import type { HTMLButtonAttributes } from "svelte/elements";
  import { Icon, hueStyle, press, tokenMs, type Hue, type IconName } from "$lib/ui";

  interface Props extends Omit<HTMLButtonAttributes, "children"> {
    icon: IconName;
    hue: Hue;
    name: string;
    /** One-line description revealed on hover/focus; omitted for presets without one. */
    hint?: string | null;
    active?: boolean;
  }

  const ICON_SIZE = 30;
  const CHECK_SIZE = 18;
  const BOUNCE_FRAMES: Keyframe[] = [
    { transform: "scale(1)" },
    { transform: "scale(0.93)", offset: 0.35 },
    { transform: "scale(1.04)", offset: 0.7 },
    { transform: "scale(1)" },
  ];

  let { icon, hue, name, hint = null, active = false, onclick, class: className, style, ...rest }: Props = $props();

  const id = $props.id();
  let button: HTMLButtonElement | undefined = $state();

  function playBounce() {
    const duration = tokenMs("--dur-4");
    if (duration > 0) button?.animate(BOUNCE_FRAMES, { duration, easing: "cubic-bezier(0.34, 1.56, 0.64, 1)" });
  }
</script>

<button
  bind:this={button}
  type="button"
  class={["card slab", active && "active", className]}
  style="{hueStyle(hue)}{style ?? ''}"
  aria-pressed={active}
  aria-describedby={hint ? `${id}-hint` : undefined}
  onclick={(event) => {
    playBounce();
    onclick?.(event);
  }}
  use:press
  {...rest}
>
  <span class={["icon", hint && "has-hint"]}><Icon name={icon} size={ICON_SIZE} /></span>
  {#if hint}<span class="hint" id="{id}-hint">{hint}</span>{/if}
  <span class="check" aria-hidden="true"><Icon name="check" size={CHECK_SIZE} /></span>
  <span class="name display">{name}</span>
</button>

<style>
  .card {
    --lift: var(--lift-2);
    position: relative;
    display: grid;
    align-content: space-between;
    width: 100%;
    height: 132px;
    padding: var(--s-3) var(--s-4) var(--s-4);
    border-radius: var(--r-xl);
    background: var(--c);
    color: var(--on-c);
    text-align: left;
  }

  /* The active preset sits higher on a taller shadow. */
  .active {
    --lift: var(--lift-3);
  }

  .icon {
    display: grid;
    place-items: center;
    width: 44px;
    height: 44px;
    border-radius: var(--r-md);
    background: color-mix(in srgb, var(--on-c) 16%, transparent);
    transition:
      transform var(--dur-3) var(--ease-spring),
      opacity var(--dur-2) var(--ease-out);
  }

  .card:hover .icon:not(.has-hint),
  .card:focus-visible .icon:not(.has-hint) {
    transform: rotate(-8deg) scale(1.08);
  }

  .check {
    position: absolute;
    top: var(--s-3);
    right: var(--s-3);
    display: grid;
    place-items: center;
    width: 28px;
    height: 28px;
    border-radius: var(--r-pill);
    background: var(--on-c);
    color: var(--c);
    opacity: 0;
    transform: scale(0.4);
    transition:
      opacity var(--dur-2) var(--ease-out),
      transform var(--dur-3) var(--ease-spring);
  }

  .active .check {
    opacity: 1;
    transform: none;
  }

  .name {
    /* Room above the capitals so accents (Á, Ó) are not clipped by the ellipsis box. */
    padding-block: 0.3em 0;
    margin-top: -0.3em;
    font-size: var(--fs-xl);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  /* On hover or focus the hint takes the icon's place at the top of the card. */
  .hint {
    position: absolute;
    top: var(--s-3);
    left: var(--s-4);
    right: var(--s-4);
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 4;
    line-clamp: 4;
    overflow: hidden;
    font-size: var(--fs-xs);
    line-height: 1.3;
    opacity: 0;
    transform: translateY(6px);
    transition:
      opacity var(--dur-3) var(--ease-out),
      transform var(--dur-3) var(--ease-out);
  }

  .card:hover .hint,
  .card:focus-visible .hint {
    opacity: 0.95;
    transform: none;
  }

  .card:hover .icon.has-hint,
  .card:focus-visible .icon.has-hint {
    opacity: 0;
    transform: scale(0.6);
  }
</style>
