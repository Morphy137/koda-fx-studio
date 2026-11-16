<script lang="ts">
  // The window's title bar. The window is undecorated, so this bar is the drag region (a double
  // click on it maximises, handled by Tauri's drag-region script) and carries the app mark, the
  // engine status, the mute switch and the window controls.
  import { app, engine } from "$lib/audio";
  import { onMount } from "svelte";
  import { indicatorStatus } from "$lib/audio/stream-safe.js";
  import { InfoPopover } from "$lib/ui";
  import { streamSafe, streamSafeUi } from "$lib/audio/stream-safe.svelte";
  import { t } from "$lib/i18n/index.svelte";
  import { Icon } from "$lib/ui";
  import EnginePill from "./EnginePill.svelte";
  import MuteButton from "./MuteButton.svelte";
  import WindowControls from "./WindowControls.svelte";
  import { isDesktop } from "./desktop-window";

  const MARK_ICON_SIZE = 18;
  let anchor = $state<HTMLButtonElement | null>(null);
  let open = $state(false);
  const status = $derived(indicatorStatus(streamSafe.snapshot));
  const reason = $derived(streamSafe.snapshot?.findings?.[0] ? t(streamSafe.snapshot.findings[0].code) : t(status === 'unknown' ? 'stream_safe.incomplete' : 'stream_safe.no_findings'));
  onMount(() => streamSafeUi.background());
</script>

<header class="titlebar" data-tauri-drag-region>
  <div class="brand" data-tauri-drag-region>
    <span class="mark" data-tauri-drag-region aria-hidden="true"><Icon name="microphone" size={MARK_ICON_SIZE} /></span>
    <span class="name display" data-tauri-drag-region>{t("app.title")}</span>
  </div>
  <span class="spacer" data-tauri-drag-region></span>
  <button bind:this={anchor} class:warning={status === 'warning'} class:clear={status === 'clear'} class="stream-status" title={reason} aria-expanded={open} onclick={() => open = !open}>{t('stream_safe.info_title')}: {t(`stream_safe.status_${status}`)}</button>
  <InfoPopover bind:open {anchor} label={t('stream_safe.info_title')} title={t('stream_safe.info_title')}>
    <p>{reason}</p><a href="/mixer" onclick={() => open = false}>{t('stream_safe.open_mixer')}</a>
  </InfoPopover>
  {#if app.phase === "ready"}
    {#if streamSafe.snapshot?.stream_mode_active || engine.snapshot?.stream_mode_active}
      <span role="status" class="stream-mode">{t("stream_safe.mode_on")}</span>
    {/if}
    <EnginePill />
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
    transform: rotate(-6deg);
  }

  .name {
    padding-top: 2px;
    font-size: var(--fs-lg);
    letter-spacing: 0.08em;
  }

  .stream-status { border: 1px solid currentColor; border-radius: var(--r-pill); padding: 3px 9px; background: var(--surface); color: var(--ink); cursor: pointer; white-space: nowrap; }
  .stream-status.warning { background: var(--warn); color: var(--on-warn); }
  .stream-status.clear { background: var(--ok); color: var(--on-ok); }
  .stream-status:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
  .spacer {
    flex: 1;
    align-self: stretch;
  }
</style>
