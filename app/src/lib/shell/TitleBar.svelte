<script lang="ts">
  // The window's title bar. The window is undecorated, so this bar is the drag region (a double
  // click on it maximises, handled by Tauri's drag-region script) and carries the app mark, the
  // problem alert, the stream mode and mute switches and the window controls.
  import { app } from "$lib/audio";
  import { onMount } from "svelte";
  import { streamSafeUi } from "$lib/audio/stream-safe.svelte";
  import { t } from "$lib/i18n/index.svelte";
  import { Icon } from "$lib/ui";
  import AppProfileIndicator from "./AppProfileIndicator.svelte";
  import IssuesButton from "./IssuesButton.svelte";
  import MuteButton from "./MuteButton.svelte";
  import StreamModeButton from "./StreamModeButton.svelte";
  import WindowControls from "./WindowControls.svelte";
  import { isDesktop } from "./desktop-window";

  const MARK_ICON_SIZE = 18;
  onMount(() => streamSafeUi.background());

  // Easter egg: the mark shakes when clicked, and after enough quick clicks it stays tilted.
  const TILT_DEG = -6;
  const SHAKE_MS = 420;
  const SHAKE_SWING_DEG = [0, -12, 10, -7, 4, 0];
  const CLICKS_TO_TILT = 3;
  const CLICK_WINDOW_MS = 1200;
  let tilted = $state(false);
  let clicks = 0;
  let lastClick = 0;

  function shake(event: MouseEvent) {
    const now = performance.now();
    clicks = now - lastClick > CLICK_WINDOW_MS ? 1 : clicks + 1;
    lastClick = now;
    if (clicks >= CLICKS_TO_TILT) tilted = true;
    const base = tilted ? TILT_DEG : 0;
    if (matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    (event.currentTarget as HTMLElement).animate(
      SHAKE_SWING_DEG.map((swing) => ({ transform: `rotate(${base + swing}deg)` })),
      { duration: SHAKE_MS, easing: "ease-in-out" },
    );
  }
</script>

<header class="titlebar" data-tauri-drag-region>
  <div class="brand" data-tauri-drag-region>
    <button type="button" class="mark" class:tilted aria-label={t("app.title")} onclick={shake}>
      <Icon name="microphone" size={MARK_ICON_SIZE} />
    </button>
    <span class="name display" data-tauri-drag-region>{t("app.title")}</span>
  </div>
  <span class="spacer" data-tauri-drag-region></span>
  {#if app.phase === "ready"}
    <AppProfileIndicator />
    <IssuesButton />
    <StreamModeButton />
    <MuteButton />
  {/if}
  {#if isDesktop}<WindowControls />{/if}
</header>

<style>
  .titlebar {
    grid-area: titlebar;
    display: flex;
    align-items: center;
    gap: var(--s-3);
    height: var(--titlebar-height);
    padding: 0 var(--s-2) 0 var(--s-3);
    background: var(--sunken);
    color: var(--on-sunken);
    user-select: none;
  }

  .brand {
    display: flex;
    align-items: center;
    gap: var(--s-2);
  }

  .mark {
    display: grid;
    place-items: center;
    width: 26px;
    height: 26px;
    border-radius: var(--r-sm);
    background: var(--accent);
    color: var(--on-accent);
    box-shadow: 0 var(--lift-1) 0 var(--accent-deep);
    border: 0;
    padding: 0;
    cursor: inherit;
    transition: transform 0.25s ease;
  }

  .mark.tilted {
    transform: rotate(-6deg);
  }

  .name {
    padding-top: 2px;
    font-size: var(--fs-lg);
    letter-spacing: 0.08em;
  }

  .spacer {
    flex: 1;
    align-self: stretch;
  }
</style>
