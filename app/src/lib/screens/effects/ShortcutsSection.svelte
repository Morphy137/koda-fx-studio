<script lang="ts">
  // Global keyboard shortcuts section: displays each binding as Retro-Mod keycaps, supports inline
  // capture recording (Esc and Tab cancel, Backspace/Delete unbinds), Reset to defaults, validation
  // feedback and per-action OS registration warnings.
  import {
    SHORTCUT_ACTIONS,
    chain,
    errorLabel,
    shortcutActionLabel,
    type ServiceError,
    type ShortcutAction,
    type ShortcutBindings,
  } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Badge, Button, Callout, Icon, IconButton, Kbd, Panel } from "$lib/ui";
  import {
    interpretCaptureKey,
    liveModifiersFromEvent,
    splitShortcutTokens,
  } from "./shortcut-capture";

  const ICON_SIZE = 20;

  const headingId = $props.id();

  let recordingAction = $state<ShortcutAction | null>(null);
  let liveModifiers = $state<string[]>([]);
  let saving = $state(false);
  let resetting = $state(false);
  let validationError = $state<ServiceError | null>(null);

  const bindings = $derived(chain.shortcuts.bindings);
  const warnings = $derived(chain.shortcuts.warnings);

  function stopRecording() {
    recordingAction = null;
    liveModifiers = [];
  }

  function toggleRecording(action: ShortcutAction) {
    validationError = null;
    if (recordingAction === action) {
      stopRecording();
      return;
    }
    recordingAction = action;
    liveModifiers = [];
  }

  async function commitBinding(action: ShortcutAction, binding: string | null) {
    stopRecording();
    saving = true;
    validationError = null;
    const next: ShortcutBindings = {
      ...bindings,
      [action]: binding,
    };
    const result = await chain.updateShortcuts(next);
    saving = false;
    if (!result.ok) {
      validationError = result.error;
    }
  }

  async function handleReset() {
    stopRecording();
    validationError = null;
    resetting = true;
    await chain.resetShortcuts();
    resetting = false;
  }

  $effect(() => {
    const activeAction = recordingAction;
    if (!activeAction) return;

    // The listeners go away in the effect cleanup, which runs after this tick: a second keydown
    // arriving before that must neither commit nor cancel again.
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
          void commitBinding(activeAction, null);
          return;
        case "commit":
          finished = true;
          void commitBinding(activeAction, outcome.accelerator);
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
      stopRecording();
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
</script>

<section class="section" aria-labelledby={headingId}>
  <Panel padding="lg">
    <div class="header">
      <div class="title-group">
        <span class="icon-badge" aria-hidden="true"><Icon name="keyboard" size={ICON_SIZE} /></span>
        <div>
          <h2 id={headingId} class="display">{t("effects.shortcuts.title")}</h2>
          <p class="subtitle">{t("effects.shortcuts.subtitle")}</p>
        </div>
      </div>
      <Button
        variant="soft"
        hue="neutral"
        size="sm"
        icon="refresh"
        loading={resetting}
        disabled={saving}
        onclick={() => void handleReset()}
      >
        {t("effects.shortcuts.reset")}
      </Button>
    </div>

    {#if validationError}
      <div class="error-banner">
        <Callout variant="danger" icon="error">{errorLabel(validationError)}</Callout>
      </div>
    {/if}

    <ul class="rows" role="list">
      {#each SHORTCUT_ACTIONS as action (action)}
        {@const binding = bindings[action]}
        {@const tokens = splitShortcutTokens(binding)}
        {@const warning = warnings[action]}
        {@const isRecording = recordingAction === action}
        <li class={["row", isRecording && "recording"]}>
          <div class="row-main">
            <div class="action-info">
              <span class="action-name">{shortcutActionLabel(action)}</span>
              {#if isRecording}
                <span class="record-hint">{t("effects.shortcuts.recording_hint")}</span>
              {/if}
            </div>

            <div class="binding-slot">
              {#if isRecording}
                <span class="recording-pill" role="status" aria-live="polite">
                  {#if liveModifiers.length > 0}
                    {#each liveModifiers as mod, index (mod)}
                      {#if index > 0}<span class="plus" aria-hidden="true">+</span>{/if}
                      <Kbd>{mod}</Kbd>
                    {/each}
                    <span class="plus" aria-hidden="true">+</span>
                    <span class="waiting-dot">…</span>
                  {:else}
                    {t("effects.shortcuts.recording")}
                  {/if}
                </span>
              {:else if tokens.length > 0}
                <span class="keycaps" aria-label={binding ?? undefined}>
                  {#each tokens as token, index (`${token}-${index}`)}
                    {#if index > 0}<span class="plus" aria-hidden="true">+</span>{/if}
                    <Kbd>{token}</Kbd>
                  {/each}
                </span>
              {:else}
                <Badge hue="neutral" variant="soft" size="sm">{t("effects.shortcuts.unbound")}</Badge>
              {/if}
            </div>

            <div class="row-actions">
              <Button
                size="sm"
                variant={isRecording ? "solid" : "soft"}
                hue={isRecording ? "danger" : "accent"}
                icon={isRecording ? "close" : "record"}
                disabled={saving || resetting}
                aria-label={t("effects.shortcuts.record_label", { action: shortcutActionLabel(action) })}
                aria-pressed={isRecording}
                onclick={() => toggleRecording(action)}
              >
                {isRecording ? t("common.cancel") : t("effects.shortcuts.record")}
              </Button>
              <IconButton
                icon="trash"
                size="sm"
                variant="ghost"
                hue="neutral"
                disabled={binding === null || saving || resetting}
                label={t("effects.shortcuts.clear_label", { action: shortcutActionLabel(action) })}
                onclick={() => void commitBinding(action, null)}
              />
            </div>
          </div>

          {#if warning}
            <div class="warning-row" role="alert">
              <Badge hue="warn" variant="solid" size="sm" icon="warning">
                {t("effects.shortcuts.warning_label")}
              </Badge>
              <span class="warning-text">{warning}</span>
            </div>
          {/if}
        </li>
      {/each}
    </ul>
  </Panel>
</section>

<style>
  .header {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--s-3);
    margin-bottom: var(--s-4);
  }

  .title-group {
    display: flex;
    align-items: center;
    gap: var(--s-3);
  }

  .icon-badge {
    display: grid;
    flex: none;
    place-items: center;
    width: 40px;
    height: 40px;
    border-radius: var(--r-md);
    background: var(--surface-2);
    color: var(--ink);
    box-shadow: 0 var(--lift-1) 0 var(--shadow-color);
  }

  .subtitle {
    font-size: var(--fs-sm);
    color: var(--ink-soft);
  }

  .error-banner {
    margin-bottom: var(--s-4);
  }

  .rows {
    display: grid;
    gap: var(--s-3);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .row {
    display: grid;
    gap: var(--s-2);
    padding: var(--s-3) var(--s-4);
    border-radius: var(--r-lg);
    background: var(--surface-2);
    transition: box-shadow var(--dur-2) var(--ease-out);
  }

  .row.recording {
    box-shadow: var(--focus-ring);
  }

  .row-main {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto auto;
    align-items: center;
    gap: var(--s-3) var(--s-4);
  }

  .action-info {
    display: grid;
    gap: var(--s-1);
    min-width: 0;
  }

  .action-name {
    font-weight: 600;
    color: var(--ink);
  }

  .record-hint {
    font-size: var(--fs-xs);
    color: var(--ink-soft);
  }

  .binding-slot {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    min-height: 32px;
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
    .row-main {
      grid-template-columns: minmax(0, 1fr);
      justify-items: start;
    }

    .binding-slot {
      justify-content: flex-start;
    }
  }
</style>
