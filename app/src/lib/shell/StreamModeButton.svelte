<script lang="ts">
  // The Stream mode switch in the title bar: one click from any screen. It mirrors the toggle on
  // the Stream Safe screen and the optional global shortcut, all of which flip the same state.
  import { chain, engine } from "$lib/audio";
  import { streamSafe, streamSafeUi } from "$lib/audio/stream-safe.svelte";
  import { t } from "$lib/i18n/index.svelte";
  import { Button } from "$lib/ui";
  import { tip } from "./tip";

  // The engine snapshot is the freshest source: it follows the tray and shortcut toggles at once.
  const active = $derived(engine.snapshot?.stream_mode_active ?? streamSafe.snapshot?.stream_mode_active ?? false);
  const shortcut = $derived(chain.shortcuts.bindings.toggle_stream_mode ?? undefined);
  const hint = $derived(t(active ? "stream_safe.mode_toggle_off_hint" : "stream_safe.mode_toggle_on_hint"));
</script>

<span class="slot">
<Button
  class="stream-mode-btn"
  size="sm"
  hue={active ? "accent" : "neutral"}
  icon="headphones"
  aria-pressed={active}
  aria-label={`${t("stream_safe.mode_label")}. ${hint}`}
  disabled={streamSafe.busy}
  onclick={() => void streamSafeUi.toggle()}
  {@attach tip({ text: hint, shortcut })}
>
  {t("stream_safe.mode_label")}
</Button>
</span>

<style>
  /* Same shape and type as the mute button and the pills: one control language in the bar. The
     wrapper adds the specificity needed to override Button's own scoped size rules. */
  .slot {
    display: inline-flex;
    align-items: center;
  }

  .slot :global(.stream-mode-btn) {
    --height: var(--titlebar-pill-height);
    --lift: var(--lift-1);
    height: var(--titlebar-pill-height);
    gap: var(--s-1);
    padding: 0 var(--s-2);
    font-size: var(--fs-sm);
  }

  .slot :global(.stream-mode-btn svg) {
    width: 14px;
    height: 14px;
  }
</style>
