<script lang="ts">
  // One sound as a flat coloured pad: mode icon, name, shortcut hint and length, with a progress
  // bar while it plays. A loading pad shows a spinner; an unavailable one is muted, says why and
  // offers a reload. The "more" button opens the same menu as a right click.
  import { tick } from "svelte";
  import { errorLabel, soundboard, type SoundInfo } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Button, Icon, IconButton, Kbd, Spinner, hueStyle, press } from "$lib/ui";
  import { padLabel, pressPad } from "./sound-actions";
  import { MODE_ICONS, formatDuration, isPressable, playedLengthMs, soundHue } from "./sound-visuals";

  interface Props {
    sound: SoundInfo;
  }

  const MODE_ICON_SIZE = 20;
  const STATE_ICON_SIZE = 20;
  const MORE_ICON_SIZE = 18;
  const TAG_ICON_SIZE = 14;

  let { sound }: Props = $props();

  let button: HTMLButtonElement | undefined = $state();

  const hue = $derived(soundHue(sound));
  const info = $derived(soundboard.playback.get(sound.id));
  const preparing = $derived(sound.state === "preparing");
  const playing = $derived(info !== undefined);
  const fraction = $derived(info && info.length_ms > 0 ? Math.min(1, info.position_ms / info.length_ms) : 0);
  const length = $derived(playedLengthMs(sound));
  const unavailableReason = $derived(
    errorLabel({ code: sound.error ?? "audio.sound_load_failed", message: "" }),
  );

  /** Alt+Left / Alt+Right move the pad one place; focus follows it to its new spot. */
  async function onkeydown(event: KeyboardEvent) {
    if (!event.altKey || (event.key !== "ArrowLeft" && event.key !== "ArrowRight")) return;
    event.preventDefault();
    await soundboard.move(sound.id, event.key === "ArrowLeft" ? -1 : 1);
    await tick();
    button?.focus({ preventScroll: false });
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

<div class={["pad", playing && "playing"]} style={hueStyle(sound.state === "unavailable" ? "neutral" : hue)}>
  {#if isPressable(sound)}
    <button
      bind:this={button}
      type="button"
      class="card slab"
      aria-label={padLabel(sound)}
      aria-pressed={playing || preparing}
      aria-busy={preparing}
      onclick={() => pressPad(sound)}
      {onkeydown}
      use:press
    >
      <span class="top">
        <span class="chip" aria-hidden="true">
          {#if preparing}
            <Spinner size={MODE_ICON_SIZE} />
          {:else}
            <Icon name={MODE_ICONS[sound.mode]} size={MODE_ICON_SIZE} />
          {/if}
        </span>
        {#if sound.long}
          <span class="tag" title={t("soundboard.pad.long_label")}>
            <Icon name="clock" size={TAG_ICON_SIZE} />
            <span class="tag-text">{t("soundboard.pad.long")}</span>
          </span>
        {/if}
      </span>
      <span class="name display">{sound.name}</span>
      <span class="foot">
        {#if preparing}
          <span class="status" role="status">{t("soundboard.pad.preparing")}</span>
        {:else if playing}
          <span class="bars" aria-hidden="true"><i></i><i></i><i></i></span>
          <span class="status">{t("soundboard.pad.playing")}</span>
        {:else if length !== null}
          <span class="status">{formatDuration(length)}</span>
        {/if}
        {#if sound.shortcut}
          <Kbd class="hint" aria-label={t("soundboard.shortcut.keys", { shortcut: sound.shortcut })}>
            {sound.shortcut}
          </Kbd>
        {/if}
      </span>
      <span
        class="progress"
        role="progressbar"
        aria-label={t("soundboard.pad.progress", { name: sound.name })}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={Math.round(fraction * 100)}
        hidden={!playing}
      >
        <span class="progress-fill" style:--fraction={fraction}></span>
      </span>
    </button>
  {:else if sound.state === "loading"}
    <div class="card loading" role="group" aria-busy="true" aria-label={sound.name}>
      <span class="chip" aria-hidden="true"><Spinner size={MODE_ICON_SIZE} /></span>
      <span class="name display">{sound.name}</span>
      <span class="foot"><span class="status">{t("soundboard.pad.loading")}</span></span>
    </div>
  {:else}
    <div class="card unavailable" role="group" aria-label={sound.name}>
      <span class="chip" aria-hidden="true"><Icon name="warning" size={STATE_ICON_SIZE} /></span>
      <span class="name display">{sound.name}</span>
      <span class="reason" role="status">{unavailableReason}</span>
      <Button
        size="sm"
        variant="soft"
        hue="neutral"
        icon="refresh"
        aria-label={t("soundboard.pad.reload_label", { name: sound.name })}
        onclick={() => void soundboard.reload(sound.id)}
      >
        {t("soundboard.pad.reload")}
      </Button>
    </div>
  {/if}

  <IconButton
    class="more"
    icon="more-horizontal"
    size="sm"
    variant="ghost"
    hue="ink"
    label={t("soundboard.pad.more", { name: sound.name })}
    aria-haspopup="menu"
    onclick={openMenu}
  />
</div>

<style>
  .pad {
    position: relative;
    height: 100%;
  }

  .card {
    --lift: var(--lift-2);
    position: relative;
    display: grid;
    grid-template-rows: auto 1fr auto;
    gap: var(--s-2);
    width: 100%;
    height: 100%;
    min-height: 132px;
    padding: var(--s-3) var(--s-4) var(--s-4);
    border-radius: var(--r-xl);
    background: var(--c);
    color: var(--on-c);
    text-align: left;
    overflow: hidden;
  }

  .playing .card {
    --lift: var(--lift-3);
  }

  .top {
    display: flex;
    align-items: center;
    gap: var(--s-2);
    min-width: 0;
    padding-right: var(--s-6);
  }

  .tag {
    display: inline-flex;
    align-items: center;
    gap: var(--s-1);
    min-width: 0;
    padding: var(--s-1) var(--s-2);
    border-radius: var(--r-pill);
    background: color-mix(in srgb, var(--on-c) 16%, transparent);
    font-size: var(--fs-xs);
    line-height: 1;
  }

  .tag-text {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .chip {
    flex: none;
    display: grid;
    place-items: center;
    width: 36px;
    height: 36px;
    border-radius: var(--r-md);
    background: color-mix(in srgb, var(--on-c) 16%, transparent);
  }

  button.card:hover .chip,
  button.card:focus-visible .chip {
    transform: rotate(-8deg) scale(1.08);
  }

  .chip {
    transition: transform var(--dur-3) var(--ease-spring);
  }

  .name {
    align-self: end;
    min-width: 0;
    font-size: var(--fs-xl);
    line-height: 1.15;
    overflow-wrap: anywhere;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }

  .foot {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--s-2);
    min-height: 24px;
    font-size: var(--fs-sm);
  }

  .status {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-family: var(--font-mono);
    font-variant-numeric: tabular-nums;
    opacity: 0.9;
  }

  .foot :global(.hint) {
    flex: none;
    max-width: 60%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .progress {
    position: absolute;
    inset: auto var(--s-4) var(--s-2);
    height: 6px;
    border-radius: var(--r-pill);
    background: color-mix(in srgb, var(--on-c) 22%, transparent);
    overflow: hidden;
  }

  .progress[hidden] {
    display: none;
  }

  .progress-fill {
    display: block;
    height: 100%;
    border-radius: var(--r-pill);
    background: var(--on-c);
    transform: scaleX(var(--fraction));
    transform-origin: left center;
  }

  .bars {
    display: inline-flex;
    flex: none;
    align-items: flex-end;
    gap: 2px;
    height: 14px;
  }

  .bars i {
    width: 3px;
    height: 100%;
    border-radius: 1px;
    background: currentColor;
    transform-origin: bottom;
    animation: bar var(--dur-loop) var(--ease-in-out) infinite alternate;
  }

  .bars i:nth-child(2) {
    animation-delay: calc(var(--dur-loop) * -0.33);
  }

  .bars i:nth-child(3) {
    animation-delay: calc(var(--dur-loop) * -0.66);
  }

  @keyframes bar {
    from {
      transform: scaleY(0.25);
    }
    to {
      transform: scaleY(1);
    }
  }

  .loading,
  .unavailable {
    background: var(--c);
    color: var(--ink-soft);
    box-shadow: 0 var(--lift-1) 0 var(--shadow-color);
  }

  .loading {
    opacity: 0.8;
  }

  .unavailable .chip {
    background: var(--warn);
    color: var(--on-warn);
  }

  .unavailable {
    grid-template-rows: auto auto 1fr auto;
  }

  .unavailable .name {
    align-self: start;
    color: var(--ink);
  }

  .reason {
    align-self: start;
    font-size: var(--fs-xs);
    line-height: 1.35;
  }

  .unavailable :global(button) {
    justify-self: start;
  }

  .pad :global(.more) {
    position: absolute;
    top: var(--s-2);
    right: var(--s-2);
    color: inherit;
    opacity: 0;
    transition: opacity var(--dur-2) var(--ease-out);
  }

  .pad:hover :global(.more),
  .pad:focus-within :global(.more),
  .pad :global(.more[aria-expanded="true"]) {
    opacity: 1;
  }

  @media (hover: none) {
    .pad :global(.more) {
      opacity: 1;
    }
  }
</style>
