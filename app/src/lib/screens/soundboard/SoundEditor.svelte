<script lang="ts">
  // The edit panel of a sound, a drawer on the right: name, trim over the waveform (handles and
  // fields in seconds), volume, mode, colour, shortcut, reload and remove. Volume, trim and the
  // name are edited as drafts so the backend's echo of an earlier value never jumps a control
  // the user is holding; the other settings apply at once.
  import { untrack } from "svelte";
  import {
    SOUND_COLOURS,
    SOUND_MODES,
    errorLabel,
    preferences,
    soundboard,
    type ServiceError,
    type SoundMode,
  } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import {
    Button,
    Callout,
    ColorSwatchPicker,
    Drawer,
    IconPicker,
    NumberField,
    SegmentedControl,
    Slider,
    TextField,
    type IconName,
    type Swatch,
  } from "$lib/ui";
  import { defaultSoundLook, iconChoices, soundLook } from "../cards/card-appearance";
  import FieldLabel from "./FieldLabel.svelte";
  import ShortcutField from "./ShortcutField.svelte";
  import { removeSound } from "./sound-actions";
  import { soundEditor } from "./sound-editor.svelte";
  import {
    MODE_ICONS,
    colourLabel,
    isTrimmable,
    modeLabel,
    msToSeconds,
    secondsToMs,
    soundHue,
  } from "./sound-visuals";
  import WaveformTrim from "./WaveformTrim.svelte";

  const DRAWER_WIDTH = "520px";
  const MAX_NAME_LENGTH = 64;
  const DEFAULT_VOLUME = 1;
  const MAX_VOLUME = 4;
  const VOLUME_STEP = 0.01;
  const PERCENT = 100;
  const TRIM_STEP_SECONDS = 0.01;
  const MIN_TRIM_GAP_MS = 20;

  const ids = $props.id();

  let nameField: HTMLInputElement | undefined = $state();
  let name = $state("");
  let nameError = $state<ServiceError | null>(null);
  let volume = $state(DEFAULT_VOLUME);
  let startMs = $state(0);
  let endMs = $state(0);
  let trimError = $state<ServiceError | null>(null);

  const sound = $derived(soundEditor.id ? soundboard.find(soundEditor.id) : undefined);
  const hue = $derived(sound ? soundHue(sound) : "accent");
  const look = $derived(sound ? soundLook(sound) : null);
  const ready = $derived(sound !== undefined && isTrimmable(sound));
  const duration = $derived(sound?.duration_ms ?? 0);
  const info = $derived(sound ? soundboard.playback.get(sound.id) : undefined);
  const playheadMs = $derived(sound && info ? sound.trim_start_ms + info.position_ms : null);
  const trimmed = $derived(ready && (startMs > 0 || endMs < duration));

  const modeOptions = $derived(
    SOUND_MODES.map((mode) => ({ value: mode, label: modeLabel(mode), icon: MODE_ICONS[mode] })),
  );
  const colourOptions = $derived<Swatch[]>(
    SOUND_COLOURS.map((colour) => ({ value: colour, label: colourLabel(colour) })),
  );

  // A sound removed elsewhere closes its panel.
  $effect(() => {
    if (soundEditor.open && soundboard.loaded && !sound) soundEditor.close();
  });

  // Each opening (or another sound) starts from what the sound says.
  $effect(() => {
    if (!soundEditor.open) return;
    const id = soundEditor.id;
    untrack(() => {
      const current = id ? soundboard.find(id) : undefined;
      if (!current) return;
      name = current.name;
      volume = current.volume;
      nameError = null;
      trimError = null;
    });
  });

  // The trim drafts follow the sound (it may finish loading while the panel is open).
  $effect(() => {
    if (!sound) return;
    startMs = sound.trim_start_ms;
    endMs = sound.trim_end_ms ?? sound.duration_ms ?? 0;
  });

  /** The icon is the sound's own overlay; choosing the default one removes the overlay. */
  function chooseIcon(icon: IconName) {
    if (!sound) return;
    preferences.setCardOverride("sound", sound.id, {
      icon: icon === defaultSoundLook(sound).icon ? undefined : icon,
    });
  }

  async function commitName() {
    if (!sound || name === sound.name) return;
    const result = await soundboard.rename(sound.id, name);
    nameError = result.ok ? null : result.error;
    if (!result.ok) name = sound.name;
  }

  async function commitTrim() {
    if (!sound || !ready) return;
    trimError = null;
    const result = await soundboard.setTrim(sound.id, startMs, endMs >= duration ? null : endMs);
    if (result.ok) return;
    trimError = result.error;
    startMs = sound.trim_start_ms;
    endMs = sound.trim_end_ms ?? duration;
  }

  function changeStart(seconds: number) {
    startMs = Math.min(secondsToMs(seconds), endMs - MIN_TRIM_GAP_MS);
    void commitTrim();
  }

  function changeEnd(seconds: number) {
    endMs = Math.max(secondsToMs(seconds), startMs + MIN_TRIM_GAP_MS);
    void commitTrim();
  }

  function resetTrim() {
    startMs = 0;
    endMs = duration;
    void commitTrim();
  }

  function initialFocus(): HTMLElement | undefined {
    return soundEditor.focus === "name" ? nameField : undefined;
  }
</script>

<Drawer
  bind:open={soundEditor.open}
  title={sound?.name ?? t("soundboard.editor.title")}
  label={t("soundboard.editor.title")}
  closeLabel={t("soundboard.editor.close")}
  {hue}
  width={DRAWER_WIDTH}
  {initialFocus}
>
  {#if sound}
    <div class="editor">
      {#if sound.state === "unavailable"}
        <Callout variant="warn" icon="warning" title={t("soundboard.editor.unavailable")}>
          {errorLabel({ code: sound.error ?? "audio.sound_load_failed", message: "" })}
        </Callout>
      {/if}

      {#if sound.long && sound.state !== "unavailable"}
        <section class="group" aria-labelledby="{ids}-long">
          <FieldLabel id="{ids}-long" label={t("soundboard.editor.long")} info={t("soundboard.editor.long_info")} />
          <p class="pending">{t("soundboard.editor.long_summary")}</p>
        </section>
      {/if}

      <section class="group" aria-labelledby="{ids}-name">
        <FieldLabel id="{ids}-name" label={t("soundboard.editor.name")} info={t("soundboard.editor.name_info")} />
        <form
          onsubmit={(event) => {
            event.preventDefault();
            void commitName();
          }}
        >
          <TextField
            bind:value={name}
            bind:inputElement={nameField}
            aria-labelledby="{ids}-name"
            placeholder={t("soundboard.editor.name_placeholder")}
            maxlength={MAX_NAME_LENGTH}
            autocomplete="off"
            error={nameError ? errorLabel(nameError) : false}
            onblur={() => void commitName()}
          />
        </form>
      </section>

      <section class="group" aria-labelledby="{ids}-trim">
        <FieldLabel id="{ids}-trim" label={t("soundboard.editor.trim")} info={t("soundboard.editor.trim_info")} />
        {#if ready}
          <WaveformTrim
            overview={sound.overview}
            durationMs={duration}
            bind:start={startMs}
            bind:end={endMs}
            {playheadMs}
            {hue}
            label={t("soundboard.editor.waveform", { name: sound.name })}
            onchange={() => void commitTrim()}
          />
          <div class="fields">
            <div class="field">
              <span id="{ids}-start" class="field-label">{t("soundboard.editor.trim_start")}</span>
              <NumberField
                value={msToSeconds(startMs)}
                min={0}
                max={msToSeconds(endMs - MIN_TRIM_GAP_MS)}
                step={TRIM_STEP_SECONDS}
                precision={2}
                unit="s"
                {hue}
                aria-labelledby="{ids}-start"
                incrementLabel={t("soundboard.editor.step_up")}
                decrementLabel={t("soundboard.editor.step_down")}
                onchange={changeStart}
              />
            </div>
            <div class="field">
              <span id="{ids}-end" class="field-label">{t("soundboard.editor.trim_end")}</span>
              <NumberField
                value={msToSeconds(endMs)}
                min={msToSeconds(startMs + MIN_TRIM_GAP_MS)}
                max={msToSeconds(duration)}
                step={TRIM_STEP_SECONDS}
                precision={2}
                unit="s"
                {hue}
                aria-labelledby="{ids}-end"
                incrementLabel={t("soundboard.editor.step_up")}
                decrementLabel={t("soundboard.editor.step_down")}
                onchange={changeEnd}
              />
            </div>
            <Button size="sm" variant="soft" hue="neutral" icon="refresh" disabled={!trimmed} onclick={resetTrim}>
              {t("soundboard.editor.trim_reset")}
            </Button>
          </div>
        {:else}
          <p class="pending">{t("soundboard.editor.waveform_pending")}</p>
        {/if}
        {#if trimError}
          <Callout variant="danger" icon="error" role="alert">{errorLabel(trimError)}</Callout>
        {/if}
      </section>

      <section class="group" aria-labelledby="{ids}-volume">
        <FieldLabel id="{ids}-volume" label={t("soundboard.editor.volume")} info={t("soundboard.editor.volume_info")} />
        <Slider
          bind:value={volume}
          min={0}
          max={MAX_VOLUME}
          step={VOLUME_STEP}
          defaultValue={DEFAULT_VOLUME}
          {hue}
          aria-labelledby="{ids}-volume"
          format={(value) => t("soundboard.mix.volume_value", { percent: Math.round(value * PERCENT) })}
          oninput={(value) => soundboard.setVolume(sound.id, value)}
        />
      </section>

      <section class="group" aria-labelledby="{ids}-mode">
        <FieldLabel id="{ids}-mode" label={t("soundboard.editor.mode")} info={t("soundboard.editor.mode_info")} />
        <SegmentedControl
          value={sound.mode}
          options={modeOptions}
          {hue}
          block
          aria-labelledby="{ids}-mode"
          onchange={(mode) => void soundboard.setMode(sound.id, mode as SoundMode)}
        />
      </section>

      <section class="group" aria-labelledby="{ids}-colour">
        <FieldLabel id="{ids}-colour" label={t("soundboard.editor.colour")} />
        <ColorSwatchPicker
          value={sound.colour}
          options={colourOptions}
          aria-labelledby="{ids}-colour"
          onchange={(colour) => void soundboard.setColour(sound.id, colour as (typeof SOUND_COLOURS)[number])}
        />
      </section>

      {#if look}
        <section class="group" aria-labelledby="{ids}-icon">
          <FieldLabel id="{ids}-icon" label={t("cards.edit.icon")} />
          <IconPicker
            value={look.icon}
            options={iconChoices(look.icon)}
            {hue}
            aria-labelledby="{ids}-icon"
            onchange={chooseIcon}
          />
        </section>
      {/if}

      <section class="group" aria-labelledby="{ids}-shortcut">
        <FieldLabel
          id="{ids}-shortcut"
          label={t("soundboard.editor.shortcut")}
          info={t("soundboard.editor.shortcut_info")}
        />
        <ShortcutField {sound} />
      </section>
    </div>
  {/if}

  {#snippet footer()}
    {#if sound}
      {#if sound.state === "unavailable"}
        <Button variant="soft" hue="neutral" icon="refresh" onclick={() => void soundboard.reload(sound.id)}>
          {t("soundboard.editor.reload")}
        </Button>
      {/if}
      <Button variant="soft" hue="danger" icon="trash" onclick={() => void removeSound(sound)}>
        {t("soundboard.editor.remove")}
      </Button>
    {/if}
  {/snippet}
</Drawer>

<style>
  .editor {
    display: grid;
    gap: var(--s-4);
  }

  .group {
    display: grid;
    gap: var(--s-3);
    padding: var(--s-3) var(--s-4) var(--s-4);
    border-radius: var(--r-lg);
    background: var(--nested-fill);
  }

  .fields {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-end;
    gap: var(--s-3);
  }

  .field {
    display: grid;
    gap: var(--s-1);
  }

  .field-label {
    font-size: var(--fs-xs);
    color: var(--ink-soft);
  }

  .pending {
    font-size: var(--fs-sm);
    color: var(--ink-soft);
  }
</style>
