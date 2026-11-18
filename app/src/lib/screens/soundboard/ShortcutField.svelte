<script lang="ts">
  // Records a sound's global shortcut: keycaps (or "no shortcut"), a record button that captures
  // the next key combination and a clear button. A refusal (a clash with another shortcut) shows
  // as an error; a warning from the operating system shows next to the kept binding.
  import { chain, errorLabel, soundboard, type ServiceError, type SoundInfo } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Badge, Button, Callout, IconButton, Kbd } from "$lib/ui";
  import {
    interpretCaptureKey,
    liveModifiersFromEvent,
    splitShortcutTokens,
  } from "$lib/screens/effects/shortcut-capture";

  interface Props {
    sound: SoundInfo;
  }

  let { sound }: Props = $props();

  let recording = $state(false);
  let liveModifiers = $state<string[]>([]);
  let saving = $state(false);
  let error = $state<ServiceError | null>(null);
  let outcomeWarning = $state<string | null>(null);

  const tokens = $derived(splitShortcutTokens(sound.shortcut));
  const warning = $derived(
    sound.shortcut ? (outcomeWarning ?? chain.shortcuts.warnings[`sound:${sound.id}`] ?? null) : null,
  );

  // Another sound starts from a clean field.
  $effect(() => {
    void sound.id;
    stopRecording();
    error = null;
    outcomeWarning = null;
  });

  function stopRecording() {
    recording = false;
    liveModifiers = [];
  }

  function toggleRecording() {
    error = null;
    if (recording) stopRecording();
    else recording = true;
  }

  async function commit(binding: string | null) {
    stopRecording();
    saving = true;
    error = null;
    const result = await soundboard.setShortcut(sound.id, binding);
    saving = false;
    if (result.ok) outcomeWarning = result.value.warning;
    else error = result.error;
  }

  $effect(() => {
    if (!recording) return;

    // The listeners go away in the cleanup, which runs after this tick: a second keydown arriving
    // before that must neither commit nor cancel again.
    let finished = false;

    const onKeyDown = (event: KeyboardEvent) => {
      const outcome = interpretCaptureKey(event);
      const passThrough = outcome.kind === "cancel" && outcome.passThrough;
      if (!passThrough) {
        event.preventDefault();
        event.stopPropagation();
        event.stopImmediatePropagation();
      }
      if (finished || event.repeat) return;

      switch (outcome.kind) {
        case "cancel":
          finished = true;
          stopRecording();
          return;
        case "unbind":
          finished = true;
          void commit(null);
          return;
        case "commit":
          finished = true;
          void commit(outcome.accelerator);
          return;
        case "wait":
          liveModifiers = liveModifiersFromEvent(event);
      }
    };

    const onKeyUp = (event: KeyboardEvent) => {
      event.preventDefault();
      event.stopPropagation();
      liveModifiers = liveModifiersFromEvent(event);
    };

    window.addEventListener("keydown", onKeyDown, { capture: true });
    window.addEventListener("keyup", onKeyUp, { capture: true });
    window.addEventListener("blur", stopRecording);

    return () => {
      window.removeEventListener("keydown", onKeyDown, { capture: true });
      window.removeEventListener("keyup", onKeyUp, { capture: true });
      window.removeEventListener("blur", stopRecording);
    };
  });
</script>

<div class="field">
  <div class="row">
    <div class="binding">
      {#if recording}
        <span class="recording" role="status" aria-live="polite">
          {#if liveModifiers.length > 0}
            {#each liveModifiers as modifier, index (modifier)}
              {#if index > 0}<span class="plus" aria-hidden="true">+</span>{/if}
              <Kbd>{modifier}</Kbd>
            {/each}
            <span class="plus" aria-hidden="true">+</span>
            <span class="plus">…</span>
          {:else}
            {t("soundboard.shortcut.recording")}
          {/if}
        </span>
      {:else if tokens.length > 0}
        <span class="keycaps" role="img" aria-label={t("soundboard.shortcut.keys", { shortcut: sound.shortcut ?? "" })}>
          {#each tokens as token, index (`${token}-${index}`)}
            {#if index > 0}<span class="plus" aria-hidden="true">+</span>{/if}
            <Kbd>{token}</Kbd>
          {/each}
        </span>
      {:else}
        <Badge hue="neutral" variant="soft" size="sm">{t("soundboard.shortcut.unbound")}</Badge>
      {/if}
    </div>
    <Button
      size="sm"
      variant={recording ? "solid" : "soft"}
      hue={recording ? "danger" : "accent"}
      icon={recording ? "close" : "record"}
      disabled={saving}
      aria-pressed={recording}
      onclick={toggleRecording}
    >
      {recording ? t("common.cancel") : t("soundboard.shortcut.record")}
    </Button>
    <IconButton
      icon="trash"
      size="sm"
      variant="ghost"
      hue="neutral"
      disabled={sound.shortcut === null || saving}
      label={t("soundboard.shortcut.clear")}
      onclick={() => void commit(null)}
    />
  </div>

  {#if recording}
    <p class="hint">{t("soundboard.shortcut.recording_hint")}</p>
  {/if}
  {#if error}
    <Callout variant="danger" icon="error" role="alert">{errorLabel(error)}</Callout>
  {/if}
  {#if warning}
    <div class="warning" role="alert">
      <Badge hue="warn" variant="solid" size="sm" icon="warning">{t("soundboard.shortcut.warning_label")}</Badge>
      <span class="warning-text">{warning}</span>
    </div>
  {/if}
</div>

<style>
  .field {
    display: grid;
    gap: var(--s-2);
  }

  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-2);
  }

  .binding {
    display: flex;
    flex: 1;
    align-items: center;
    min-width: 0;
    min-height: var(--ctl-sm);
  }

  .keycaps,
  .recording {
    display: inline-flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-1);
  }

  .recording {
    padding: var(--s-1) var(--s-3);
    border-radius: var(--r-pill);
    background: var(--accent-soft);
    font-size: var(--fs-sm);
    font-weight: 600;
  }

  .plus {
    font-family: var(--font-mono);
    font-size: var(--fs-xs);
    font-weight: 700;
    color: var(--ink-soft);
  }

  .hint {
    font-size: var(--fs-xs);
    color: var(--ink-soft);
  }

  .warning {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-2);
    padding: var(--s-2) var(--s-3);
    border-radius: var(--r-md);
    background: var(--warn-soft);
  }

  .warning-text {
    font-size: var(--fs-xs);
    line-height: 1.4;
  }
</style>
