<script lang="ts">
  // A character voice as a compact flat coloured card (matching PresetCard's slab aesthetic): icon
  // and name on one row, active check, an unsaved-changes marker and a favourite star toggle. The
  // description lives in the tooltip, which also carries the full name when it is clamped.
  import { t } from "$lib/i18n/index.svelte";
  import { Icon, hueStyle, press, tokenMs, tooltip, type Hue, type IconName } from "$lib/ui";

  interface Props {
    icon: IconName;
    hue: Hue;
    name: string;
    hint?: string | null;
    active?: boolean;
    /** The active voice has edits that are not saved. */
    modified?: boolean;
    favorite?: boolean;
    onclick?: () => void;
    onToggleFavorite?: () => void;
  }

  const ICON_SIZE = 22;
  const BADGE_ICON_SIZE = 12;
  const STAR_SIZE = 16;
  const BOUNCE_FRAMES: Keyframe[] = [
    { transform: "scale(1)" },
    { transform: "scale(0.95)", offset: 0.35 },
    { transform: "scale(1.03)", offset: 0.7 },
    { transform: "scale(1)" },
  ];

  let {
    icon,
    hue,
    name,
    hint = null,
    active = false,
    modified = false,
    favorite = false,
    onclick,
    onToggleFavorite,
  }: Props = $props();

  let button: HTMLButtonElement | undefined = $state();

  const favoriteLabel = $derived(
    t(favorite ? "effects.characters.favorite_remove" : "effects.characters.favorite_add", { name }),
  );
  const tip = $derived(hint ? `${name}. ${hint}` : name);

  function playBounce() {
    const duration = tokenMs("--dur-4");
    if (duration > 0) button?.animate(BOUNCE_FRAMES, { duration, easing: "cubic-bezier(0.34, 1.56, 0.64, 1)" });
  }
</script>

<div class={["character-card", active && "active"]} style={hueStyle(hue)}>
  <button
    bind:this={button}
    type="button"
    class="card slab"
    aria-pressed={active}
    onclick={() => {
      playBounce();
      onclick?.();
    }}
    use:press
    use:tooltip={{ text: tip, placement: "bottom" }}
  >
    <span class="icon" aria-hidden="true">
      <Icon name={icon} size={ICON_SIZE} />
      <span class="badge check"><Icon name="check" size={BADGE_ICON_SIZE} /></span>
    </span>
    <span class="name display">{name}</span>
    {#if modified}
      <span class="modified" role="img" aria-label={t("effects.characters.modified")}>
        <Icon name="pencil" size={BADGE_ICON_SIZE} />
      </span>
    {/if}
  </button>

  <button
    type="button"
    class={["star-btn", favorite && "favorited"]}
    aria-label={favoriteLabel}
    aria-pressed={favorite}
    onclick={(event) => {
      event.stopPropagation();
      // Toggling reorders the grid, and moving this focused button fires `blur` mid-reconcile: hide
      // the tooltip first so that blur finds nothing to hide (Svelte forbids that state write).
      event.currentTarget.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
      onToggleFavorite?.();
    }}
    use:press
    use:tooltip={{ text: favoriteLabel, placement: "top" }}
  >
    <span class="star-face"><Icon name={favorite ? "star-filled" : "star"} size={STAR_SIZE} /></span>
  </button>
</div>

<style>
  .character-card {
    position: relative;
  }

  .card {
    --lift: var(--lift-2);
    position: relative;
    display: flex;
    align-items: center;
    gap: var(--s-3);
    width: 100%;
    min-height: 64px;
    padding: var(--s-2) calc(var(--ctl-md) + var(--s-1)) var(--s-2) var(--s-3);
    border-radius: var(--r-lg);
    background: var(--c);
    color: var(--on-c);
    text-align: left;
  }

  .active .card {
    --lift: var(--lift-3);
  }

  .icon {
    position: relative;
    display: grid;
    flex: none;
    place-items: center;
    width: 40px;
    height: 40px;
    border-radius: var(--r-md);
    background: color-mix(in srgb, var(--on-c) 16%, transparent);
    transition: transform var(--dur-3) var(--ease-spring);
  }

  .card:hover .icon,
  .card:focus-visible .icon {
    transform: rotate(-8deg) scale(1.06);
  }

  .badge {
    position: absolute;
    right: -6px;
    bottom: -6px;
    display: grid;
    place-items: center;
    width: 18px;
    height: 18px;
    border-radius: var(--r-pill);
    background: var(--on-c);
    color: var(--c);
    opacity: 0;
    transform: scale(0.4);
    transition:
      opacity var(--dur-2) var(--ease-out),
      transform var(--dur-3) var(--ease-spring);
  }

  .active .badge {
    opacity: 1;
    transform: none;
  }

  .name {
    flex: 1;
    min-width: 0;
    padding-top: 0.2em;
    font-size: var(--fs-md);
    line-height: 1.15;
    overflow-wrap: anywhere;
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    overflow: hidden;
  }

  .modified {
    position: absolute;
    top: calc(var(--s-1) * -1);
    left: calc(var(--s-1) * -1);
    display: grid;
    place-items: center;
    width: 20px;
    height: 20px;
    border-radius: var(--r-pill);
    background: var(--on-c);
    color: var(--c);
    box-shadow: 0 var(--lift-1) 0 var(--c-deep);
  }

  .star-btn {
    position: absolute;
    top: 50%;
    right: var(--s-1);
    display: grid;
    place-items: center;
    width: var(--ctl-md);
    height: var(--ctl-md);
    border-radius: var(--r-pill);
    color: var(--on-c);
    opacity: 0.78;
    transform: translateY(-50%);
    transition:
      opacity var(--dur-2) var(--ease-out),
      transform var(--dur-3) var(--ease-spring);
  }

  .star-face {
    display: grid;
    place-items: center;
    width: 28px;
    height: 28px;
    border-radius: var(--r-pill);
    background: color-mix(in srgb, var(--on-c) 16%, transparent);
    transition:
      background-color var(--dur-2) var(--ease-out),
      color var(--dur-2) var(--ease-out);
  }

  .character-card:hover .star-btn,
  .star-btn:focus-visible,
  .star-btn.favorited {
    opacity: 1;
  }

  .star-btn:hover .star-face {
    background: color-mix(in srgb, var(--on-c) 28%, transparent);
  }

  .star-btn.favorited .star-face {
    background: var(--on-c);
    color: var(--c);
  }

  .star-btn:active {
    transform: translateY(-50%) scale(0.9);
  }
</style>
