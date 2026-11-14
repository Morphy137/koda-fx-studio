<script lang="ts">
  // A preset as a large coloured card: its icon, its name and, for factory presets, an info button
  // that opens a popover with the full description. The active preset is raised and checked;
  // applying plays a short bounce.
  import type { HTMLButtonAttributes } from "svelte/elements";
  import { t } from "$lib/i18n/index.svelte";
  import { Icon, Popover, hueStyle, press, tokenMs, tooltip, type Hue, type IconName } from "$lib/ui";

  interface Props extends Omit<HTMLButtonAttributes, "children"> {
    icon: IconName;
    hue: Hue;
    name: string;
    /** Full description shown in an info popover; omitted for presets without one. */
    hint?: string | null;
    active?: boolean;
  }

  const ICON_SIZE = 30;
  const CHECK_SIZE = 18;
  const INFO_ICON_SIZE = 16;
  const POPOVER_ICON_SIZE = 20;
  const BOUNCE_FRAMES: Keyframe[] = [
    { transform: "scale(1)" },
    { transform: "scale(0.93)", offset: 0.35 },
    { transform: "scale(1.04)", offset: 0.7 },
    { transform: "scale(1)" },
  ];

  let { icon, hue, name, hint = null, active = false, onclick, class: className, style, ...rest }: Props = $props();

  let button: HTMLButtonElement | undefined = $state();
  let infoButton: HTMLButtonElement | undefined = $state();
  let infoOpen = $state(false);

  function playBounce() {
    const duration = tokenMs("--dur-4");
    if (duration > 0) button?.animate(BOUNCE_FRAMES, { duration, easing: "cubic-bezier(0.34, 1.56, 0.64, 1)" });
  }
</script>

<div class={["preset-card", active && "active", className]} style="{hueStyle(hue)}{style ?? ''}">
  <button
    bind:this={button}
    type="button"
    class="card slab"
    aria-pressed={active}
    onclick={(event) => {
      playBounce();
      onclick?.(event);
    }}
    use:press
    {...rest}
  >
    <span class="icon"><Icon name={icon} size={ICON_SIZE} /></span>
    <span class="check" aria-hidden="true"><Icon name="check" size={CHECK_SIZE} /></span>
    <span class="name display">{name}</span>
  </button>

  {#if hint}
    <button
      bind:this={infoButton}
      type="button"
      class="info-btn"
      aria-label={t("presets.info_label", { name })}
      aria-expanded={infoOpen}
      aria-haspopup="dialog"
      onclick={() => (infoOpen = !infoOpen)}
      use:press
      use:tooltip={{ text: t("presets.info"), placement: "top" }}
    >
      <Icon name="info" size={INFO_ICON_SIZE} />
    </button>

    <Popover
      bind:open={infoOpen}
      anchor={infoButton}
      placement="bottom-end"
      arrow
      label={t("presets.info_label", { name })}
    >
      <div class="preset-popover">
        <div class="popover-head" style={hueStyle(hue)}>
          <span class="popover-icon" aria-hidden="true"><Icon name={icon} size={POPOVER_ICON_SIZE} /></span>
          <span class="display popover-title">{name}</span>
        </div>
        <p class="popover-desc">{hint}</p>
      </div>
    </Popover>
  {/if}
</div>

<style>
  .preset-card {
    position: relative;
  }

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

  .info-btn {
    position: absolute;
    top: var(--s-2);
    right: var(--s-2);
    display: grid;
    place-items: center;
    width: var(--ctl-sm);
    height: var(--ctl-sm);
    border-radius: var(--r-pill);
    background: color-mix(in srgb, var(--on-c) 16%, transparent);
    color: var(--on-c);
    opacity: 0;
    transform: scale(0.85);
    pointer-events: none;
    transition:
      opacity var(--dur-2) var(--ease-out),
      background-color var(--dur-2) var(--ease-out),
      transform var(--dur-3) var(--ease-spring);
  }

  .active .info-btn {
    right: calc(var(--s-3) + 28px + var(--s-1));
  }

  .preset-card:hover .info-btn,
  .card:focus-visible ~ .info-btn,
  .info-btn:focus-visible,
  .info-btn[aria-expanded="true"] {
    opacity: 1;
    transform: none;
    pointer-events: auto;
  }

  .info-btn:hover {
    background: color-mix(in srgb, var(--on-c) 28%, transparent);
  }

  .info-btn[data-pressed="true"] {
    transform: scale(0.92);
  }

  .preset-popover {
    display: grid;
    gap: var(--s-3);
    min-width: 220px;
    max-width: 280px;
  }

  .popover-head {
    display: inline-flex;
    align-items: center;
    gap: var(--s-2);
    justify-self: start;
    padding: var(--s-1) var(--s-3) var(--s-1) var(--s-2);
    border-radius: var(--r-pill);
    background: var(--c);
    color: var(--on-c);
  }

  .popover-icon {
    display: grid;
    place-items: center;
    flex: none;
  }

  .popover-title {
    padding-top: 0.15em;
    font-size: var(--fs-md);
  }

  .popover-desc {
    font-size: var(--fs-sm);
    line-height: 1.45;
    color: var(--ink);
  }
</style>
