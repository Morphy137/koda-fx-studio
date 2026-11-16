<script lang="ts">
  // The window's title bar. The window is undecorated, so this bar is the drag region (a double
  // click on it maximises, handled by Tauri's drag-region script) and carries the app mark, the
  // engine status, the mute switch and the window controls.
  import { app, engine } from "$lib/audio";
  import { onMount } from "svelte";
  import { indicatorStatus } from "$lib/audio/stream-safe.js";
  import { streamSafe, streamSafeUi } from "$lib/audio/stream-safe.svelte";
  import { t } from "$lib/i18n/index.svelte";
  import { Icon, hueStyle, type Hue, type IconName } from "$lib/ui";
  import { findingKey, isNote } from "$lib/screens/mixer/findings.js";
  import EnginePill from "./EnginePill.svelte";
  import MuteButton from "./MuteButton.svelte";
  import { tip } from "./tip";
  import WindowControls from "./WindowControls.svelte";
  import { isDesktop } from "./desktop-window";

  const MARK_ICON_SIZE = 18;
  const PILL_ICON_SIZE = 14;
  const STATUS_VISUALS: Record<ReturnType<typeof indicatorStatus>, { hue: Hue; icon: IconName }> = {
    clear: { hue: "ok", icon: "check" },
    warning: { hue: "warn", icon: "warning" },
    problem: { hue: "danger", icon: "error" },
    unknown: { hue: "neutral", icon: "info" },
  };

  const status = $derived(indicatorStatus(streamSafe.snapshot));
  const visual = $derived(STATUS_VISUALS[status]);
  const pillLabel = $derived(t("stream_safe.pill", { status: t(`stream_safe.status_${status}`) }));
  // The first finding that asks for attention; notes never become the reason.
  const reason = $derived.by(() => {
    const finding = streamSafe.snapshot?.findings?.find((f) => !isNote(f) && f.severity !== "info");
    if (finding) return t(`${findingKey(finding)}.title`);
    return t(status === "unknown" ? "stream_safe.unknown_title" : "stream_safe.all_clear_title");
  });
  onMount(() => streamSafeUi.background());
</script>

<header class="titlebar" data-tauri-drag-region>
  <div class="brand" data-tauri-drag-region>
    <span class="mark" data-tauri-drag-region aria-hidden="true"><Icon name="microphone" size={MARK_ICON_SIZE} /></span>
    <span class="name display" data-tauri-drag-region>{t("app.title")}</span>
  </div>
  <span class="spacer" data-tauri-drag-region></span>
  <a
    href="/mixer"
    class="pill stream-status"
    style={hueStyle(visual.hue)}
    aria-label={`${pillLabel}. ${reason}`}
    {@attach tip({ text: reason })}
  >
    <Icon name={visual.icon} size={PILL_ICON_SIZE} />
    <span class="text display-sm">{pillLabel}</span>
  </a>
  {#if app.phase === "ready"}
    {#if streamSafe.snapshot?.stream_mode_active || engine.snapshot?.stream_mode_active}
      <span role="status" class="pill stream-mode" style={hueStyle("accent")}>
        <span class="text display-sm">{t("stream_safe.mode_on")}</span>
      </span>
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

  /* Same shape and type as EnginePill and the mute button: one pill language in the bar. */
  .pill {
    display: inline-flex;
    align-items: center;
    gap: var(--s-1);
    height: var(--titlebar-pill-height);
    padding: 0 var(--s-2);
    border-radius: var(--r-pill);
    background: var(--c);
    color: var(--on-c);
    line-height: 1;
    box-shadow: 0 var(--lift-1) 0 var(--c-deep);
    white-space: nowrap;
    text-decoration: none;
    transition:
      background-color var(--dur-3) var(--ease-out),
      color var(--dur-3) var(--ease-out);
  }

  .pill .text {
    font-size: var(--fs-sm);
    line-height: 1;
    text-box: trim-both cap alphabetic;
  }

  .stream-status:focus-visible {
    outline: none;
    box-shadow: var(--focus-ring);
  }

  .spacer {
    flex: 1;
    align-self: stretch;
  }
</style>
