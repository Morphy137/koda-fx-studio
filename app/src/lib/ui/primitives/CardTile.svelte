<script lang="ts">
  // The compact card every collection uses (voices, chain presets, sounds) and, with `quiet`, the
  // "add / save" tile that ends each grid: one size, one radius, one shadow, one type scale. An icon
  // chip and the name share a row; an optional secondary line (`meta`) sits under the name. The
  // on-card buttons (favourite star, overflow menu) and the marks (active check, unsaved edits,
  // playback progress) keep fixed positions and always use the card's on-colour. A long name is
  // clipped with an ellipsis; the tooltip carries the full name and the description.
  //
  // The overflow button asks the surrounding `ContextMenu` to open by dispatching a context-menu
  // event, so the card must be rendered inside one when `menuLabel` is given.
  import type { Snippet } from "svelte";
  import type { HTMLButtonAttributes } from "svelte/elements";
  import { hueStyle, type Hue } from "../hue";
  import Icon from "../icons/Icon.svelte";
  import type { IconName } from "../icons/shapes";
  import { press, tokenMs } from "../motion";
  import { hideTooltip, tooltip } from "./tooltip-state.svelte";

  interface Props extends Omit<HTMLButtonAttributes, "children" | "name"> {
    name: string;
    icon?: IconName;
    hue?: Hue;
    /** Description added to the tooltip after the full name. */
    hint?: string | null;
    /** Raised and checked: the voice or preset in use. */
    active?: boolean;
    /** Raised without a check: a sound that is playing. */
    playing?: boolean;
    /**
     * Raised with a crisp selection highlight (e.g. expanding an editor panel below). Announced as
     * the current item unless the caller describes it with `aria-expanded`.
     */
    selected?: boolean;
    /** Softens and hatches the card face when an effect is bypassed or already in use. */
    muted?: boolean;
    /** The quiet "add" look: a neutral block instead of a coloured one. */
    quiet?: boolean;
    /** A sound that is still loading (inert and dimmed) or whose file cannot be used. */
    status?: "loading" | "unavailable";
    /** Marks the card as having unsaved edits; the text is the accessible name of the mark. */
    modifiedLabel?: string;
    /** Playback progress from 0 to 1; the bar is only drawn when it is a number. */
    progress?: number | null;
    progressLabel?: string;
    favorite?: boolean;
    /** Accessible name of the star button (it also shows as its tooltip). */
    favoriteLabel?: string;
    onToggleFavorite?: () => void;
    /** Accessible name of the overflow button; without it the button is not drawn. */
    menuLabel?: string;
    /** Replaces the icon inside the chip (a spinner, for instance). */
    glyph?: Snippet;
    /** The secondary line under the name. */
    meta?: Snippet;
    /** Interactive control anchored on the right side outside the card button. */
    trailing?: Snippet;
    ref?: HTMLButtonElement;
  }

  const ICON_SIZE = 22;
  const BADGE_ICON_SIZE = 12;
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
    hint = null,
    active = false,
    playing = false,
    selected = false,
    muted = false,
    quiet = false,
    status,
    modifiedLabel,
    progress = null,
    progressLabel,
    favorite = false,
    favoriteLabel,
    onToggleFavorite,
    menuLabel,
    glyph,
    meta,
    trailing,
    ref = $bindable(),
    class: className,
    style,
    onclick,
    ...rest
  }: Props = $props();

  // The whole tile (card and its on-card buttons) bounces as one.
  let tile = $state<HTMLDivElement>();

  const tip = $derived(hint ? `${name}. ${hint}` : name);
  const hasStar = $derived(Boolean(onToggleFavorite));
  const hasMenu = $derived(Boolean(menuLabel));
  const hasTrailing = $derived(Boolean(trailing));
  const hasExpanded = $derived(rest["aria-expanded"] !== undefined);

  function playBounce() {
    const duration = tokenMs("--dur-4");
    if (duration > 0) tile?.animate(BOUNCE_FRAMES, { duration, easing: "cubic-bezier(0.34, 1.56, 0.64, 1)" });
  }

  /** Asks the surrounding context menu to open next to the button. */
  function openMenu(event: MouseEvent & { currentTarget: HTMLElement }) {
    const rect = event.currentTarget.getBoundingClientRect();
    event.currentTarget.dispatchEvent(
      new MouseEvent("contextmenu", {
        bubbles: true,
        cancelable: true,
        clientX: rect.left + rect.width / 2,
        clientY: rect.bottom,
      }),
    );
  }
</script>

<div
  bind:this={tile}
  class={[
    "card-tile",
    active && "active",
    playing && "playing",
    selected && "selected",
    muted && "muted",
    quiet && "quiet",
    status,
    hasStar && "has-star",
    hasMenu && "has-menu",
    hasTrailing && "has-trailing",
    progress !== null && "has-progress",
    className,
  ]}
  style="{hueStyle(hue)}{style ?? ''}"
>
  <button
    bind:this={ref}
    type="button"
    class="card slab"
    aria-pressed={quiet || status || hasExpanded ? undefined : active || playing}
    aria-current={selected && !quiet && !hasExpanded ? "true" : undefined}
    aria-busy={status === "loading" || undefined}
    disabled={status === "loading"}
    onclick={(event) => {
      playBounce();
      onclick?.(event);
    }}
    use:press
    use:tooltip={{ text: tip, placement: "bottom" }}
    {...rest}
  >
    <span class="icon" aria-hidden="true">
      {#if glyph}
        {@render glyph()}
      {:else if icon}
        <Icon name={icon} size={ICON_SIZE} />
      {/if}
      {#if active && !quiet}
        <span class="badge"><Icon name="check" size={BADGE_ICON_SIZE} /></span>
      {/if}
    </span>
    <span class="text">
      <span class="name display">{name}</span>
      {#if meta}
        <span class="meta">{@render meta()}</span>
      {/if}
    </span>
    {#if modifiedLabel}
      <span class="modified" role="img" aria-label={modifiedLabel}>
        <Icon name="pencil" size={BADGE_ICON_SIZE} />
      </span>
    {/if}
    {#if progress !== null}
      <span
        class="progress"
        role="progressbar"
        aria-label={progressLabel}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={Math.round(progress * 100)}
      >
        <span class="progress-fill" style:--fraction={progress}></span>
      </span>
    {/if}
  </button>

  {#if menuLabel}
    <button
      type="button"
      class="action more"
      aria-label={menuLabel}
      aria-haspopup="menu"
      onclick={openMenu}
      use:press
      use:tooltip={{ text: menuLabel, placement: "top" }}
    >
      <span class="face"><Icon name="more-horizontal" size={ACTION_ICON_SIZE} /></span>
    </button>
  {/if}

  {#if onToggleFavorite}
    <button
      type="button"
      class={["action", "star", favorite && "favorited"]}
      aria-label={favoriteLabel}
      aria-pressed={favorite}
      onclick={(event) => {
        event.stopPropagation();
        // Toggling reorders the grid, and moving this focused button fires `blur` mid-reconcile: hide
        // the tooltip first so that blur finds nothing to hide (Svelte forbids that state write).
        hideTooltip(event.currentTarget);
        onToggleFavorite?.();
      }}
      use:press
      use:tooltip={{ text: favoriteLabel ?? "", placement: "top" }}
    >
      <span class="face"><Icon name={favorite ? "star-filled" : "star"} size={ACTION_ICON_SIZE} /></span>
    </button>
  {/if}

  {#if trailing}
    <div class="trailing" data-no-drag>
      {@render trailing()}
    </div>
  {/if}
</div>

<style>
  .card-tile {
    /* Mirrors the card's slab state (see `.slab` in base.css) so the on-card buttons, which sit
       outside the card button, rise and sink with it instead of staying put. */
    --tile-lift: var(--lift-2);
    --tile-push: 0;
    /* Room the playback bar takes at the bottom; content is centred in what is left above it. */
    --bar-room: 0px;
    position: relative;
    height: var(--card-h);
  }

  .card-tile.active,
  .card-tile.playing,
  .card-tile.selected {
    --tile-lift: var(--lift-3);
  }

  .card-tile.has-progress {
    --bar-room: calc(var(--s-1) * 2);
  }

  .card-tile:has(> .card:hover:not(:disabled, [data-pressed="true"])),
  .card-tile:has(> .action:hover),
  .card-tile:has(> .trailing:hover) {
    --tile-push: -0.25;
  }

  .card-tile:has(> .card[data-pressed="true"]:not(:disabled)) {
    --tile-push: 1;
  }

  /* Hovering an on-card button or trailing control lifts the card too: one tile, one motion. */
  .card-tile:has(> .action:hover) > .card:not(:disabled),
  .card-tile:has(> .trailing:hover) > .card:not(:disabled) {
    --push: -0.25;
  }

  .card {
    --lift: var(--lift-2);
    position: relative;
    display: flex;
    align-items: center;
    gap: var(--s-3);
    width: 100%;
    height: 100%;
    padding: 0 calc(var(--ctl-md) + var(--s-1)) var(--bar-room) var(--s-3);
    border-radius: var(--r-lg);
    background: var(--c);
    color: var(--on-c);
    text-align: left;
  }

  .has-trailing .card {
    padding-inline-end: calc(56px + var(--s-2));
  }

  .has-trailing:is(.has-star, .has-menu) .card {
    padding-inline-end: calc(var(--ctl-md) + 56px + var(--s-2));
  }

  .has-trailing.has-star.has-menu .card {
    padding-inline-end: calc(var(--ctl-md) * 2 + 56px + var(--s-2));
  }

  .active .card,
  .playing .card,
  .selected .card {
    --lift: var(--lift-3);
  }

  .card::after {
    content: "";
    position: absolute;
    inset: 0;
    border-radius: inherit;
    border: 2px solid color-mix(in oklab, var(--on-c) 62%, transparent);
    pointer-events: none;
    opacity: 0;
    transition: opacity var(--dur-2) var(--ease-out);
  }

  .selected .card::after {
    opacity: 1;
  }

  .muted .card::after {
    border-color: color-mix(in oklab, var(--ink) 50%, transparent);
  }

  .quiet .card::after {
    border-color: color-mix(in oklab, var(--ink) 45%, transparent);
  }

  @media (forced-colors: active) {
    .selected .card::after {
      border-color: Highlight;
    }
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

  .badge {
    position: absolute;
    right: calc(var(--s-1) * -1.5);
    bottom: calc(var(--s-1) * -1.5);
    display: grid;
    place-items: center;
    width: 18px;
    height: 18px;
    border-radius: var(--r-pill);
    background: var(--on-c);
    color: var(--c);
  }

  .text {
    display: grid;
    flex: 1;
    gap: 2px;
    min-width: 0;
  }

  .name {
    min-width: 0;
    font-size: var(--fs-md);
    line-height: 1.35;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .meta {
    display: flex;
    align-items: center;
    gap: var(--s-2);
    min-width: 0;
    height: var(--s-4);
    overflow: hidden;
    white-space: nowrap;
    font-family: var(--font-mono);
    font-size: var(--fs-xs);
    font-variant-numeric: tabular-nums;
    line-height: 1.3;
    opacity: 0.9;
  }

  .modified {
    position: absolute;
    top: calc(var(--s-1) * -1);
    left: calc(var(--s-1) * -1);
    z-index: 1;
    display: grid;
    place-items: center;
    width: 20px;
    height: 20px;
    border-radius: var(--r-pill);
    background: var(--on-c);
    color: var(--c);
    box-shadow: 0 var(--lift-1) 0 var(--c-deep);
  }

  .progress {
    position: absolute;
    inset: auto var(--s-3) var(--s-1);
    height: var(--s-1);
    border-radius: var(--r-pill);
    background: color-mix(in srgb, var(--on-c) 22%, transparent);
    overflow: hidden;
  }

  .progress-fill {
    display: block;
    height: 100%;
    border-radius: var(--r-pill);
    background: var(--on-c);
    transform: scaleX(var(--fraction));
    transform-origin: left center;
  }

  /* The on-card buttons: a 40 px hit target around a chip in the card's on-colour. */
  .action {
    position: absolute;
    top: calc(50% - var(--bar-room) / 2);
    right: var(--s-1);
    display: grid;
    place-items: center;
    width: var(--ctl-md);
    height: var(--ctl-md);
    border-radius: var(--r-pill);
    color: var(--on-c);
    transform: translateY(calc(-50% + var(--tile-push) * var(--tile-lift)));
    transition:
      opacity var(--dur-2) var(--ease-out),
      transform var(--dur-3) var(--ease-spring);
  }

  .action:active {
    transform: translateY(calc(-50% + var(--tile-push) * var(--tile-lift))) scale(0.9);
  }

  .face {
    display: grid;
    place-items: center;
    width: calc(var(--ctl-md) - var(--s-3));
    height: calc(var(--ctl-md) - var(--s-3));
    border-radius: var(--r-pill);
    /* Opaque on the card colour, so the name never shows through the chip. */
    background: color-mix(in srgb, var(--on-c) 16%, var(--c));
    transition:
      background-color var(--dur-2) var(--ease-out),
      color var(--dur-2) var(--ease-out);
  }

  .action:hover .face {
    background: color-mix(in srgb, var(--on-c) 28%, var(--c));
  }

  .star {
    opacity: 0.78;
  }

  .card-tile:hover .star,
  .star:focus-visible,
  .star.favorited {
    opacity: 1;
  }

  .star.favorited .face {
    background: var(--on-c);
    color: var(--c);
  }

  .more {
    right: var(--s-1);
    opacity: 0;
  }

  .has-star .more {
    right: calc(var(--ctl-md) + var(--s-1));
  }

  /* Keyboard focus only: after the menu closes, focus returns to this button, and a mouse user
     who has moved away must not see it stay visible. */
  .card-tile:hover .more,
  .card-tile:has(:focus-visible) .more {
    opacity: 1;
  }

  @media (hover: none) {
    .more {
      opacity: 1;
    }
  }

  .trailing {
    position: absolute;
    top: calc(50% - var(--bar-room) / 2);
    right: var(--s-3);
    display: flex;
    align-items: center;
    gap: var(--s-1);
    transform: translateY(calc(-50% + var(--tile-push) * var(--tile-lift)));
    transition: transform var(--dur-3) var(--ease-spring);
  }

  .has-trailing:is(.has-star, .has-menu) .trailing {
    right: calc(var(--ctl-md) + var(--s-2));
  }

  .has-trailing.has-star.has-menu .trailing {
    right: calc(var(--ctl-md) * 2 + var(--s-2));
  }

  /* Bypassed/muted card: soft tinted face with subtle diagonal hatching, keeping interaction natural. */
  .muted .card {
    --shade: var(--c-soft-shade, color-mix(in srgb, var(--c) 30%, var(--c-soft)));
    background-color: var(--c-soft);
    background-image: repeating-linear-gradient(
      135deg,
      transparent 0 5px,
      color-mix(in srgb, var(--ink) 10%, transparent) 5px 8px
    );
    color: var(--ink);
  }

  .muted .meta {
    opacity: 1;
  }

  .muted .icon {
    background: color-mix(in srgb, var(--ink) 12%, transparent);
  }

  .muted .badge,
  .muted .modified {
    background: var(--ink);
    color: var(--c-soft);
  }

  .muted .action {
    color: var(--ink);
  }

  .muted .face {
    background: color-mix(in srgb, var(--ink) 12%, var(--c-soft));
  }

  .muted .action:hover .face {
    background: color-mix(in srgb, var(--ink) 22%, var(--c-soft));
  }

  .muted .star.favorited .face {
    background: var(--ink);
    color: var(--c-soft);
  }

  /* The quiet "add" tile: a neutral block with a plain chip. */
  .quiet .card {
    --shade: var(--shadow-color);
    background: var(--surface);
    color: var(--ink-soft);
  }

  .quiet .icon {
    border-radius: var(--r-pill);
    background: var(--surface-2);
    color: var(--ink);
    transition:
      transform var(--dur-3) var(--ease-spring),
      background-color var(--dur-2) var(--ease-out),
      color var(--dur-2) var(--ease-out);
  }

  .quiet .card:hover .icon,
  .quiet .card:focus-visible .icon {
    transform: rotate(90deg) scale(1.08);
    background: var(--accent);
    color: var(--on-accent);
  }

  .loading .card {
    opacity: 0.8;
  }

  .loading .card,
  .unavailable .card {
    color: var(--ink-soft);
  }

  .unavailable .icon {
    background: var(--warn);
    color: var(--on-warn);
  }
</style>
