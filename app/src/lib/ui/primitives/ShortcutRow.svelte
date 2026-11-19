<script lang="ts">
  // Reusable keyboard shortcut binding row: displays keycaps (or unbound badge), records a new
  // accelerator via window capture listeners (Esc/Tab cancel, Backspace/Delete unbinds, blur
  // cancels), and surfaces inline validation errors and OS registration warnings.
  import Badge from "./Badge.svelte";
  import Button from "./Button.svelte";
  import Callout from "./Callout.svelte";
  import IconButton from "./IconButton.svelte";
  import Kbd from "./Kbd.svelte";
  import {
    interpretCaptureKey,
    liveModifiersFromEvent,
    splitShortcutTokens,
  } from "./shortcut-capture";

  interface Props {
    label: string;
    description?: string;
    binding: string | null;
    recording?: boolean;
    busy?: boolean;
    compact?: boolean;
    warning?: string | null;
    error?: string | null;
    recordText: string;
    cancelText: string;
    recordingText: string;
    recordingHintText: string;
    unboundText: string;
    recordAriaLabel: string;
    clearAriaLabel: string;
    warningLabel: string;
    onrecord?: () => void;
    onclear?: () => void;
    oncommit?: (binding: string | null) => void;
    oncancel?: () => void;
    class?: string;
  }

  let {
    label,
    description,
    binding,
    recording = false,
    busy = false,
    compact = false,
    warning = null,
    error = null,
    recordText,
    cancelText,
    recordingText,
    recordingHintText,
    unboundText,
    recordAriaLabel,
    clearAriaLabel,
    warningLabel,
    onrecord,
    onclear,
    oncommit,
    oncancel,
    class: className,
  }: Props = $props();

  let liveModifiers = $state<string[]>([]);

  const tokens = $derived(splitShortcutTokens(binding));
  const hasInfo = $derived(label.trim().length > 0 || Boolean(description));
  const headless = $derived(compact && !hasInfo);

  $effect(() => {
    if (!recording) {
      liveModifiers = [];
      return;
    }

    // Listeners detach on cleanup after this tick, so guard against a second keydown firing first.
    let finished = false;

    const onKeyDown = (event: KeyboardEvent) => {
      const outcome = interpretCaptureKey(event);
      const passThrough = outcome.kind === "cancel" && outcome.passThrough;
      if (!passThrough) {
        event.preventDefault();
        event.stopPropagation();
        event.stopImmediatePropagation();
      }
      if (finished || busy || event.repeat) return;

      switch (outcome.kind) {
        case "cancel":
          finished = true;
          liveModifiers = [];
          oncancel?.();
          return;
        case "unbind":
          finished = true;
          liveModifiers = [];
          oncommit?.(null);
          return;
        case "commit":
          finished = true;
          liveModifiers = [];
          oncommit?.(outcome.accelerator);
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

    const onWindowBlur = () => {
      if (finished) return;
      finished = true;
      liveModifiers = [];
      oncancel?.();
    };

    window.addEventListener("keydown", onKeyDown, { capture: true });
    window.addEventListener("keyup", onKeyUp, { capture: true });
    window.addEventListener("blur", onWindowBlur);

    return () => {
      window.removeEventListener("keydown", onKeyDown, { capture: true });
      window.removeEventListener("keyup", onKeyUp, { capture: true });
      window.removeEventListener("blur", onWindowBlur);
    };
  });

  function handleRecordToggle() {
    if (busy) return;
    if (recording) oncancel?.();
    else onrecord?.();
  }

  function handleClear() {
    if (busy || binding === null) return;
    if (onclear) onclear();
    else oncommit?.(null);
  }
</script>

<div
  class={[
    "shortcut-row",
    compact && "compact",
    headless && "headless",
    recording && "recording",
    className,
  ]}
>
  <div class="row-main">
    {#if hasInfo}
      <div class="row-info">
        {#if label}<span class="row-label">{label}</span>{/if}
        {#if description}<span class="row-description">{description}</span>{/if}
      </div>
    {/if}

    <div class="binding-slot">
      {#if recording}
        <span class="recording-pill" role="status" aria-live="polite">
          {#if liveModifiers.length > 0}
            {#each liveModifiers as mod, index (mod)}
              {#if index > 0}<span class="plus" aria-hidden="true">+</span>{/if}
              <Kbd>{mod}</Kbd>
            {/each}
            <span class="plus" aria-hidden="true">+</span>
            <span class="waiting-dot">…</span>
          {:else}
            {recordingText}
          {/if}
        </span>
      {:else if tokens.length > 0}
        <span class="keycaps" role="img" aria-label={binding ?? undefined}>
          {#each tokens as token, index (`${token}-${index}`)}
            {#if index > 0}<span class="plus" aria-hidden="true">+</span>{/if}
            <Kbd>{token}</Kbd>
          {/each}
        </span>
      {:else}
        <Badge hue="neutral" variant="soft" size="sm">{unboundText}</Badge>
      {/if}
    </div>

    <div class="row-actions">
      <Button
        size="sm"
        variant={recording ? "solid" : "soft"}
        hue={recording ? "danger" : "accent"}
        icon={recording ? "close" : "record"}
        disabled={busy}
        aria-label={recording ? cancelText : recordAriaLabel}
        aria-pressed={recording}
        onclick={handleRecordToggle}
      >
        {recording ? cancelText : recordText}
      </Button>
      <IconButton
        icon="trash"
        size="sm"
        variant="ghost"
        hue="neutral"
        disabled={binding === null || busy}
        label={clearAriaLabel}
        onclick={handleClear}
      />
    </div>
  </div>

  {#if recording}
    <p class="record-hint">{recordingHintText}</p>
  {/if}

  {#if error}
    <Callout variant="danger" icon="error" role="alert">{error}</Callout>
  {/if}

  {#if warning}
    <div class="warning-row" role="alert">
      <Badge hue="warn" variant="solid" size="sm" icon="warning">{warningLabel}</Badge>
      <span class="warning-text">{warning}</span>
    </div>
  {/if}
</div>

<style>
  .shortcut-row {
    display: grid;
    gap: var(--s-2);
    min-width: 0;
    padding: var(--s-3) var(--s-4);
    border-radius: var(--r-lg);
    background: var(--nested-fill, var(--surface-2));
    transition: box-shadow var(--dur-2) var(--ease-out);
  }

  .shortcut-row.compact {
    padding: var(--s-2) var(--s-3);
    border-radius: var(--r-md);
  }

  .shortcut-row.headless {
    padding: 0;
    border-radius: 0;
    background: transparent;
  }

  .shortcut-row.recording:not(.headless) {
    box-shadow: var(--focus-ring);
  }

  .shortcut-row.headless.recording .recording-pill {
    box-shadow: var(--focus-ring);
  }

  .row-main {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto auto;
    align-items: center;
    gap: var(--s-2) var(--s-4);
  }

  .compact .row-main {
    gap: var(--s-2) var(--s-3);
  }

  .headless .row-main {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-2);
  }

  .row-info {
    display: grid;
    gap: 2px;
    min-width: 0;
  }

  .row-label {
    font-weight: 600;
    color: var(--ink);
  }

  .compact .row-label {
    font-size: var(--fs-sm);
  }

  .row-description {
    font-size: var(--fs-xs);
    line-height: 1.35;
    color: var(--ink-soft);
  }

  .binding-slot {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    min-height: var(--ctl-sm);
  }

  .headless .binding-slot {
    flex: 1;
    justify-content: flex-start;
    min-width: 0;
  }

  .keycaps,
  .recording-pill {
    display: inline-flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-1);
  }

  .recording-pill {
    padding: var(--s-1) var(--s-3);
    border-radius: var(--r-pill);
    background: var(--accent-soft);
    color: var(--ink);
    font-size: var(--fs-sm);
    font-weight: 600;
  }

  .waiting-dot {
    font-family: var(--font-mono);
    font-weight: 700;
  }

  .plus {
    font-family: var(--font-mono);
    font-size: var(--fs-xs);
    font-weight: 700;
    color: var(--ink-soft);
  }

  .row-actions {
    display: flex;
    align-items: center;
    gap: var(--s-1);
  }

  .record-hint {
    font-size: var(--fs-xs);
    color: var(--ink-soft);
  }

  .warning-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-2);
    padding: var(--s-2) var(--s-3);
    border-radius: var(--r-md);
    background: var(--warn-soft);
    color: var(--ink);
  }

  .warning-text {
    font-size: var(--fs-xs);
    line-height: 1.4;
  }

  @media (max-width: 720px) {
    .shortcut-row:not(.headless) .row-main {
      grid-template-columns: minmax(0, 1fr);
      justify-items: start;
    }

    .shortcut-row:not(.headless) .binding-slot {
      justify-content: flex-start;
    }
  }
</style>
