<script lang="ts">
  // The shared "Edit appearance" dialog of voices, chain presets and sounds: name, colour and icon,
  // with a live preview card. Presets, user-made voices and sounds keep their real rename command
  // for the name, and a sound's colour stays in the backend; the rest (colours, icons and the name
  // of a built-in voice) is an overlay in the UI preferences (see `card-appearance`). "Reset
  // appearance" restores the defaults.
  import { untrack } from "svelte";
  import {
    characters,
    errorLabel,
    preferences,
    presets,
    soundboard,
    type ServiceError,
    type SoundColour,
  } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import {
    Button,
    CardTile,
    ColorSwatchPicker,
    IconPicker,
    Modal,
    TextField,
    toast,
    type Hue,
    type IconName,
    type Swatch,
  } from "$lib/ui";
  import { characterNameError } from "../effects/character-actions";
  import { appearanceDialog } from "./appearance-dialog.svelte";
  import {
    CARD_COLOURS,
    defaultPresetLook,
    defaultSoundLook,
    defaultVoiceLook,
    iconChoices,
    presetLook,
    soundLook,
    voiceLook,
    type CardLook,
  } from "./card-appearance";

  const MAX_NAME_LENGTH = 48;
  const MAX_SOUND_NAME_LENGTH = 64;
  const SOUND_DEFAULT_COLOUR: SoundColour = "accent";
  const EMPTY_LOOK: CardLook = { name: "", hue: "accent", icon: "sliders" };

  const ids = $props.id();

  let name = $state("");
  let hue = $state<Hue>("accent");
  let icon = $state<IconName>("sliders");
  let error = $state<ServiceError | null>(null);
  let busy = $state(false);
  let field: HTMLInputElement | undefined = $state();

  /** The item as the stores know it now, so a stale target never edits an outdated copy. */
  const live = $derived.by(() => {
    const target = appearanceDialog.target;
    if (!target) return null;
    if (target.kind === "voice") return { ...target, entry: characters.find(target.entry.id) ?? target.entry };
    if (target.kind === "preset") return { ...target, entry: presets.find(target.entry.id) ?? target.entry };
    return { ...target, sound: soundboard.find(target.sound.id) ?? target.sound };
  });
  const kind = $derived(live?.kind ?? "voice");
  const id = $derived(live === null ? "" : live.kind === "sound" ? live.sound.id : live.entry.id);
  /** The look the item has with no customisation. */
  const base = $derived.by((): CardLook => {
    if (live === null) return EMPTY_LOOK;
    if (live.kind === "voice") return defaultVoiceLook(live.entry);
    if (live.kind === "preset") return defaultPresetLook(live.entry);
    return defaultSoundLook(live.sound);
  });
  /** The look the item has now. */
  const current = $derived.by((): CardLook => {
    if (live === null) return EMPTY_LOOK;
    if (live.kind === "voice") return voiceLook(live.entry);
    if (live.kind === "preset") return presetLook(live.entry);
    return soundLook(live.sound);
  });
  /** Built-in voices are renamed through the overlay; every other item by its own command. */
  const builtIn = $derived(live !== null && live.kind === "voice" && live.entry.kind === "factory");
  const customised = $derived(
    live === null
      ? false
      : live.kind === "sound"
        ? preferences.cardOverride("sound", id) !== undefined || live.sound.colour !== SOUND_DEFAULT_COLOUR
        : preferences.cardOverride(live.kind, id) !== undefined,
  );
  const colours = $derived<Swatch[]>(CARD_COLOURS.map((value) => ({ value, label: t(`cards.colour.${value}`) })));
  const icons = $derived(iconChoices(icon));
  /** The neutral colour of the Clean voice is not one of the choices; the dialog itself stays accented. */
  const dialogHue = $derived<Hue>(hue === "neutral" ? "accent" : hue);

  // Every opening starts from what the item looks like now.
  $effect(() => {
    if (!appearanceDialog.open) return;
    untrack(() => {
      name = current.name;
      hue = current.hue;
      icon = current.icon;
      error = null;
    });
  });

  function nameError(failure: ServiceError): string {
    return kind === "voice" ? characterNameError(failure) : errorLabel(failure);
  }

  /** Renames a user voice or preset, or a sound; resolves with the id it has afterwards, null on failure. */
  async function rename(): Promise<string | null> {
    if (live === null) return null;
    const trimmed = name.trim();
    const result = await renameResult(live, trimmed);
    if (result === null || result.ok) return result?.value ?? id;
    error = result.error;
    return null;
  }

  async function renameResult(
    target: NonNullable<typeof live>,
    trimmed: string,
  ): Promise<{ ok: true; value: string } | { ok: false; error: ServiceError } | null> {
    if (target.kind === "sound") {
      if (trimmed === target.sound.name) return null;
      const result = await soundboard.rename(id, trimmed);
      return result.ok ? { ok: true, value: result.value.id } : result;
    }
    if (builtIn || trimmed === current.name) return null;
    const result = target.kind === "voice" ? await characters.rename(id, trimmed) : await presets.rename(id, trimmed);
    return result.ok ? { ok: true, value: result.value.id } : result;
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    if (busy || live === null) return;
    busy = true;
    error = null;
    const finalId = await rename();
    if (finalId === null) {
      busy = false;
      return;
    }
    const trimmed = name.trim();
    preferences.setCardOverride(live.kind, finalId, {
      icon: icon !== base.icon ? icon : undefined,
      ...(live.kind === "sound" ? {} : { colour: hue !== base.hue ? hue : undefined }),
      ...(builtIn ? { name: trimmed && trimmed !== base.name ? trimmed : undefined } : {}),
    });
    if (live.kind === "sound" && hue !== live.sound.colour) await soundboard.setColour(finalId, hue as SoundColour);
    busy = false;
    appearanceDialog.open = false;
  }

  function reset() {
    if (live === null) return;
    preferences.resetCardOverride(live.kind, id);
    if (live.kind === "sound") void soundboard.setColour(id, SOUND_DEFAULT_COLOUR);
    toast.ok(t("cards.edit.reset_done", { name: base.name }));
    appearanceDialog.open = false;
  }
</script>

<Modal
  bind:open={appearanceDialog.open}
  title={t("cards.edit.title")}
  size="md"
  hue={dialogHue}
  closeLabel={t("common.close")}
  initialFocus={() => field}
>
  <form id="appearance-form" class="form" onsubmit={submit}>
    <div class="preview" inert aria-hidden="true">
      <CardTile name={name.trim() || base.name} {icon} {hue} active />
    </div>

    <TextField
      bind:value={name}
      bind:inputElement={field}
      label={t("cards.edit.name")}
      maxlength={kind === "sound" ? MAX_SOUND_NAME_LENGTH : MAX_NAME_LENGTH}
      autocomplete="off"
      error={error ? nameError(error) : false}
    />

    <section class="group" aria-labelledby="{ids}-colour">
      <span id="{ids}-colour" class="eyebrow">{t("cards.edit.colour")}</span>
      <ColorSwatchPicker
        value={hue}
        options={colours}
        aria-labelledby="{ids}-colour"
        onchange={(value) => (hue = value as Hue)}
      />
    </section>

    <section class="group" aria-labelledby="{ids}-icon">
      <span id="{ids}-icon" class="eyebrow">{t("cards.edit.icon")}</span>
      <IconPicker bind:value={icon} options={icons} {hue} aria-labelledby="{ids}-icon" />
    </section>
  </form>
  {#snippet footer()}
    <Button variant="soft" hue="neutral" icon="refresh" disabled={!customised} onclick={reset}>
      {t("cards.edit.reset")}
    </Button>
    <span class="spacer"></span>
    <Button variant="soft" hue="neutral" onclick={() => (appearanceDialog.open = false)}>
      {t("common.cancel")}
    </Button>
    <Button type="submit" form="appearance-form" icon="check" loading={busy}>{t("common.save")}</Button>
  {/snippet}
</Modal>

<style>
  .form {
    display: grid;
    gap: var(--s-4);
  }

  .preview {
    width: min(100%, 260px);
    padding-bottom: var(--lift-3);
  }

  .group {
    display: grid;
    gap: var(--s-3);
    padding: var(--s-3) var(--s-4) var(--s-4);
    border-radius: var(--r-lg);
    background: var(--nested-fill);
  }

  .spacer {
    flex: 1;
  }
</style>
