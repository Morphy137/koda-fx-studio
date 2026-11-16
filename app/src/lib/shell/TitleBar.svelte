<script lang="ts">
  // The window's title bar. The window is undecorated, so this bar is the drag region (a double
  // click on it maximises, handled by Tauri's drag-region script) and carries the app mark, the
  // engine status, the mute switch and the window controls.
  import { app, engine } from "$lib/audio";
  import { onMount } from "svelte";
  import { indicatorStatus } from "$lib/audio/stream-safe.js";
  import { InfoPopover, hueStyle } from "$lib/ui";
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
  <button bind:this={anchor} class="stream-status display-sm" style={hueStyle(status === 'warning' ? 'warn' : status === 'clear' ? 'ok' : 'neutral')} title={reason} aria-expanded={open} aria-haspopup="dialog" onclick={() => open = !open}><Icon name={status === 'warning' ? 'warning' : status === 'clear' ? 'check' : 'info'} size={14} />{t('stream_safe.info_title')}: {t(`stream_safe.status_${status}`)}</button>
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

  .stream-status, .stream-mode { display: inline-flex; align-items: center; gap: var(--s-1); height: var(--titlebar-pill-height); padding: 0 var(--s-2); border-radius: var(--r-pill); background: var(--c); color: var(--on-c); box-shadow: 0 var(--lift-1) 0 var(--c-deep); font-size: var(--fs-sm); line-height: 1; white-space: nowrap; }
  .stream-status { --on-warn: var(--sunken); cursor: pointer; }
  .stream-status:focus-visible { box-shadow: var(--focus-ring); }
  .stream-mode { background: var(--accent); color: var(--on-accent); box-shadow: 0 var(--lift-1) 0 var(--accent-deep); }
  .spacer {
    flex: 1;
    align-self: stretch;
  }
</style>
