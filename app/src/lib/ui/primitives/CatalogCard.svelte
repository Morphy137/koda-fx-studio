<script lang="ts">
  // Retro-Mod Flat catalog tile for browsing effects in the Effects Market: uniform 112 px height,
  // hard-shadowed slab face (soft face when already in the active chain), light-tinted selection
  // ring, top-right favourite toggle and bottom-right hover quick-add action.
  import type { HTMLButtonAttributes } from "svelte/elements";
  import { hueStyle, type Hue } from "../hue";
  import Icon from "../icons/Icon.svelte";
  import type { IconName } from "../icons/shapes";
  import { press, tokenMs } from "../motion";
  import { tooltip } from "./tooltip-state.svelte";

  interface Props extends Omit<HTMLButtonAttributes, "children" | "name" | "onclick"> {
    name: string;
    icon?: IconName;
    hue?: Hue;
    subtitle?: string;
    statusLabel?: string;
    selected?: boolean;
    used?: boolean;
    favorite?: boolean;
    favoriteLabel?: string;
    onToggleFavorite?: () => void;
    quickAddLabel?: string;
    onQuickAdd?: () => void;
    onclick?: (e: MouseEvent) => void;
    ref?: HTMLButtonElement;
  }

  const ICON_SIZE = 22;
  const ACTION_ICON_SIZE = 16;
  const BOUNCE_FRAMES: Keyframe[] = [
    { transform: "scale(1)" },
    { transform: "scale(0.95)", offset: 0.35 },
    { transform: "scale(1.03)", offset: 0.7 },
    { transform: "scale(1)" },
  ];

  let {
    name,
    icon,
    hue = "accent",
    subtitle,
    statusLabel,
    selected = false,
    used = false,
    favorite = false,
    favoriteLabel,
    onToggleFavorite,
    quickAddLabel,
    onQuickAdd,
    ref = $bindable(),
    class: className,
    style,
    onclick,
    ...rest
  }: Props = $props();

  let tile = $state<HTMLDivElement>();

  const tip = $derived(subtitle ? `${name}. ${subtitle}` : name);
  const hasStar = $derived(Boolean(onToggleFavorite));
  const hasQuickAdd = $derived(!used && Boolean(onQuickAdd));

  function playBounce() {
    const duration = tokenMs("--dur-4");
    if (duration > 0) tile?.animate(BOUNCE_FRAMES, { duration, easing: "cubic-bezier(0.34, 1.56, 0.64, 1)" });
  }
</script>

<div
  bind:this={tile}
  class={[
    "catalog-card",
    selected && "selected",
    used && "used",
    hasStar && "has-star",
    hasQuickAdd && "has-quick-add",
    className,
  ]}
  style="{hueStyle(hue)}{style ?? ''}"
>
  <button
    bind:this={ref}
    type="button"
    class="card slab"
    aria-pressed={selected}
    onclick={(event) => {
      playBounce();
      onclick?.(event);
    }}
    use:press
    use:tooltip={{ text: tip, placement: "bottom" }}
    {...rest}
  >
    <span class="top">
      {#if icon}
        <span class="icon" aria-hidden="true">
          <Icon name={icon} size={ICON_SIZE} />
        </span>
      {/if}
      <span class="text">
        <span class="name display">{name}</span>
        {#if subtitle}
          <span class="subtitle">{subtitle}</span>
        {/if}
      </span>
    </span>
    {#if statusLabel}
      <span class="foot">
        <span class="status"><span class="status-text">{statusLabel}</span></span>
      </span>
    {/if}
  </button>

  {#if onToggleFavorite}
    <button
      type="button"
      class={["action", "star", favorite && "favorited"]}
      aria-label={favoriteLabel}
      aria-pressed={favorite}
      onclick={(event) => {
        event.stopPropagation();
        // Toggling can reorder the grid; clear any open tooltip before DOM moves trigger blur.
        event.currentTarget.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
        onToggleFavorite?.();
      }}
      use:press
      use:tooltip={{ text: favoriteLabel ?? "", placement: "top", disabled: !favoriteLabel }}
    >
      <span class="face"><Icon name={favorite ? "star-filled" : "star"} size={ACTION_ICON_SIZE} /></span>
    </button>
  {/if}

  {#if hasQuickAdd}
    <button
      type="button"
      class="action quick-add"
      aria-label={quickAddLabel}
      onclick={(event) => {
        event.stopPropagation();
        event.currentTarget.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
        onQuickAdd?.();
      }}
      use:press
      use:tooltip={{ text: quickAddLabel ?? "", placement: "top", disabled: !quickAddLabel }}
    >
      <span class="face"><Icon name="plus" size={ACTION_ICON_SIZE} /></span>
    </button>
  {/if}
</div>

<style>
  .catalog-card {
    --tile-lift: var(--lift-2);
    --tile-push: 0;
    position: relative;
    height: 112px;
  }

  .catalog-card.selected {
    --tile-lift: var(--lift-3);
  }

  .catalog-card:has(> .card:hover:not(:disabled, [data-pressed="true"])),
  .catalog-card:has(> .action:hover) {
    --tile-push: -0.25;
  }

  .catalog-card:has(> .card[data-pressed="true"]:not(:disabled)) {
    --tile-push: 1;
  }

  .catalog-card:has(> .action:hover) > .card:not(:disabled) {
    --push: -0.25;
  }

  .card {
    --lift: var(--lift-2);
    position: relative;
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    gap: var(--s-2);
    width: 100%;
    height: 100%;
    padding: var(--s-3);
    border-radius: var(--r-lg);
    background: var(--c);
    color: var(--on-c);
    text-align: left;
  }

  .selected .card {
    --lift: var(--lift-3);
  }

  .card::after {
    content: "";
    position: absolute;
    inset: 0;
    border-radius: inherit;
    border: 3px solid color-mix(in oklab, var(--thumb) 94%, transparent);
    pointer-events: none;
    opacity: 0;
    transition: opacity var(--dur-2) var(--ease-out);
  }

  .selected .card::after {
    opacity: 1;
  }

  @media (forced-colors: active) {
    .selected .card::after {
      border-color: Highlight;
    }
  }

  .top {
    display: flex;
    align-items: flex-start;
    gap: var(--s-3);
    width: 100%;
    min-width: 0;
  }

  .has-star .top {
    padding-inline-end: calc(var(--ctl-md) - var(--s-2));
  }

  .icon {
    position: relative;
    display: grid;
    flex: none;
    place-items: center;
    width: var(--ctl-md);
    height: var(--ctl-md);
    border-radius: var(--r-md);
    background: color-mix(in srgb, var(--on-c) 16%, transparent);
    transition: transform var(--dur-3) var(--ease-spring);
  }

  .card:hover:not(:disabled) .icon,
  .card:focus-visible .icon {
    transform: rotate(-8deg) scale(1.06);
  }

  .text {
    display: grid;
    flex: 1;
    gap: 2px;
    min-width: 0;
  }

  .name {
    min-width: 0;
    padding-top: 0.25em;
    margin-top: -0.25em;
    font-size: var(--fs-md);
    line-height: 1.25;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .subtitle {
    display: -webkit-box;
    min-width: 0;
    overflow: hidden;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    font-size: var(--fs-xs);
    line-height: 1.3;
    opacity: 0.9;
  }

  .foot {
    display: flex;
    align-items: center;
    gap: var(--s-2);
    width: 100%;
    min-width: 0;
  }

  .has-quick-add .foot {
    padding-inline-end: calc(var(--ctl-md) - var(--s-2));
  }

  .status {
    display: inline-flex;
    align-items: center;
    max-width: 100%;
    height: 20px;
    padding: 0 var(--s-2);
    border-radius: var(--r-pill);
    background: color-mix(in srgb, var(--on-c) 18%, transparent);
    color: var(--on-c);
    font-family: var(--font-display);
    font-stretch: var(--display-stretch);
    font-size: var(--fs-xs);
    font-weight: 700;
    letter-spacing: var(--display-tracking);
    text-transform: uppercase;
  }

  .status-text {
    min-width: 0;
    padding-top: 0.25em;
    margin-top: -0.25em;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    line-height: 1;
    text-box: trim-both cap alphabetic;
  }

  /* Corner action buttons share a 40 px hit target around a 28 px pill face. */
  .action {
    position: absolute;
    right: var(--s-1);
    display: grid;
    place-items: center;
    width: var(--ctl-md);
    height: var(--ctl-md);
    border-radius: var(--r-pill);
    color: var(--on-c);
    transform: translateY(calc(var(--tile-push) * var(--tile-lift)));
    transition:
      opacity var(--dur-2) var(--ease-out),
      transform var(--dur-3) var(--ease-spring);
  }

  .action:active {
    transform: translateY(calc(var(--tile-push) * var(--tile-lift))) scale(0.9);
  }

  .face {
    display: grid;
    place-items: center;
    width: calc(var(--ctl-md) - var(--s-3));
    height: calc(var(--ctl-md) - var(--s-3));
    border-radius: var(--r-pill);
    background: color-mix(in srgb, var(--on-c) 16%, var(--c));
    transition:
      background-color var(--dur-2) var(--ease-out),
      color var(--dur-2) var(--ease-out);
  }

  .action:hover .face {
    background: color-mix(in srgb, var(--on-c) 28%, var(--c));
  }

  .star {
    top: var(--s-1);
    opacity: 0.78;
  }

  .catalog-card:hover .star,
  .star:focus-visible,
  .star.favorited {
    opacity: 1;
  }

  .star.favorited .face {
    background: var(--on-c);
    color: var(--c);
  }

  .quick-add {
    bottom: var(--s-1);
    opacity: 0;
  }

  .quick-add:hover .face,
  .quick-add:focus-visible .face {
    background: var(--on-c);
    color: var(--c);
  }

  .catalog-card:hover .quick-add,
  .catalog-card:has(:focus-visible) .quick-add {
    opacity: 1;
  }

  @media (hover: none) {
    .quick-add {
      opacity: 1;
    }
  }

  /* Already in chain: soft tinted face keeping full legibility across all themes. */
  .used .card {
    --shade: var(--c-soft-shade, color-mix(in srgb, var(--c) 30%, var(--c-soft)));
    background: var(--c-soft);
    color: var(--ink);
  }

  .used .icon {
    background: color-mix(in srgb, var(--ink) 12%, transparent);
  }

  .used .subtitle {
    opacity: 0.85;
  }

  .used .status {
    background: color-mix(in srgb, var(--ink) 12%, transparent);
    color: var(--ink);
  }

  .used .action {
    color: var(--ink);
  }

  .used .face {
    background: color-mix(in srgb, var(--ink) 12%, var(--c-soft));
  }

  .used .action:hover .face {
    background: color-mix(in srgb, var(--ink) 22%, var(--c-soft));
  }

  .used .star.favorited .face {
    background: var(--ink);
    color: var(--c-soft);
  }
</style>
