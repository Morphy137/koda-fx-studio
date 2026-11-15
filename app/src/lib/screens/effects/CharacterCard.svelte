<script lang="ts">
  // A character voice as a flat coloured card (matching PresetCard's slab aesthetic): icon, name,
  // one-line description, active marker and a top-right favourite star toggle.
  import { t } from "$lib/i18n/index.svelte";
  import { Icon, hueStyle, press, tokenMs, tooltip, type Hue, type IconName } from "$lib/ui";

  interface Props {
    icon: IconName;
    hue: Hue;
    name: string;
    hint?: string | null;
    active?: boolean;
    favorite?: boolean;
    onclick?: () => void;
    onToggleFavorite?: () => void;
  }

  const ICON_SIZE = 28;
  const CHECK_SIZE = 18;
  const STAR_SIZE = 16;
  const BOUNCE_FRAMES: Keyframe[] = [
    { transform: "scale(1)" },
    { transform: "scale(0.93)", offset: 0.35 },
    { transform: "scale(1.04)", offset: 0.7 },
    { transform: "scale(1)" },
  ];

  let {
    icon,
    hue,
    name,
    hint = null,
    active = false,
    favorite = false,
    onclick,
    onToggleFavorite,
  }: Props = $props();

  let button: HTMLButtonElement | undefined = $state();

  const favoriteLabel = $derived(
    t(favorite ? "effects.characters.favorite_remove" : "effects.characters.favorite_add", { name }),
  );

  function playBounce() {
    const duration = tokenMs("--dur-4");
    if (duration > 0) button?.animate(BOUNCE_FRAMES, { duration, easing: "cubic-bezier(0.34, 1.56, 0.64, 1)" });
  }

  // Defer tooltip updates to hover/focus so mutating `favoriteLabel` never runs `tooltip.update()` inside `$effect`.
  function starTooltip(node: HTMLElement, getText: () => string) {
    let tip: ReturnType<typeof tooltip> | undefined;
    const sync = () => {
      tip?.update?.({ text: getText(), placement: "top" });
    };
    node.addEventListener("pointerenter", sync, { capture: true });
    node.addEventListener("focus", sync, { capture: true });
    tip = tooltip(node, { text: getText(), placement: "top" });
    return {
      destroy() {
        node.removeEventListener("pointerenter", sync, { capture: true });
        node.removeEventListener("focus", sync, { capture: true });
        tip?.destroy?.();
      },
    };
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
  >
    <span class="icon" aria-hidden="true"><Icon name={icon} size={ICON_SIZE} /></span>
    <span class="check" aria-hidden="true"><Icon name="check" size={CHECK_SIZE} /></span>
    <div class="meta">
      <span class="name display">{name}</span>
      {#if hint}
        <span class="hint" use:tooltip={{ text: hint, placement: "bottom" }}>{hint}</span>
      {/if}
    </div>
  </button>

  <button
    type="button"
    class={["star-btn", favorite && "favorited"]}
    aria-label={favoriteLabel}
    aria-pressed={favorite}
    onclick={(event) => {
      event.stopPropagation();
      event.currentTarget.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
      onToggleFavorite?.();
    }}
    use:press
    use:starTooltip={() => favoriteLabel}
  >
    <Icon name={favorite ? "star-filled" : "star"} size={STAR_SIZE} />
  </button>
</div>

<style>
  .character-card {
    position: relative;
  }

  .card {
    --lift: var(--lift-2);
    position: relative;
    display: grid;
    align-content: space-between;
    gap: var(--s-2);
    width: 100%;
    min-height: 148px;
    padding: var(--s-3) var(--s-4) var(--s-4);
    border-radius: var(--r-xl);
    background: var(--c);
    color: var(--on-c);
    text-align: left;
  }

  .active .card {
    --lift: var(--lift-3);
  }

  .icon {
    display: grid;
    place-items: center;
    width: 44px;
    height: 44px;
    border-radius: var(--r-md);
    background: color-mix(in srgb, var(--on-c) 16%, transparent);
    transition: transform var(--dur-3) var(--ease-spring);
  }

  .card:hover .icon,
  .card:focus-visible .icon {
    transform: rotate(-8deg) scale(1.08);
  }

  .check {
    position: absolute;
    top: var(--s-3);
    right: calc(var(--s-3) + var(--ctl-sm) + var(--s-2));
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

  .meta {
    display: grid;
    gap: var(--s-1);
    min-width: 0;
  }

  .name {
    padding-block: 0.3em 0;
    margin-top: -0.3em;
    font-size: var(--fs-xl);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .hint {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--fs-xs);
    line-height: 1.3;
    opacity: 0.88;
  }

  .star-btn {
    position: absolute;
    top: var(--s-3);
    right: var(--s-3);
    display: grid;
    place-items: center;
    width: var(--ctl-sm);
    height: var(--ctl-sm);
    border-radius: var(--r-pill);
    background: color-mix(in srgb, var(--on-c) 16%, transparent);
    color: var(--on-c);
    opacity: 0.78;
    transition:
      opacity var(--dur-2) var(--ease-out),
      background-color var(--dur-2) var(--ease-out),
      color var(--dur-2) var(--ease-out),
      transform var(--dur-3) var(--ease-spring);
  }

  .character-card:hover .star-btn,
  .star-btn:focus-visible,
  .star-btn.favorited {
    opacity: 1;
  }

  .star-btn:hover {
    background: color-mix(in srgb, var(--on-c) 28%, transparent);
    transform: scale(1.06);
  }

  .star-btn.favorited {
    background: var(--on-c);
    color: var(--c);
  }

  .star-btn.favorited:hover {
    background: var(--on-c);
    transform: scale(1.08);
  }

  .star-btn:active {
    transform: scale(0.9);
  }
</style>
