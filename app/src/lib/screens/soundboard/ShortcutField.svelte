<script lang="ts">
  // Records a sound's global shortcut by wrapping the shared compact `ShortcutRow` primitive.
  import { chain, errorLabel, soundboard, type ServiceError, type SoundInfo } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { ShortcutRow } from "$lib/ui";

  interface Props {
    sound: SoundInfo;
  }

  let { sound }: Props = $props();

  let recording = $state(false);
  let saving = $state(false);
  let error = $state<ServiceError | null>(null);
  let outcomeWarning = $state<string | null>(null);

  const warning = $derived(
    sound.shortcut ? (outcomeWarning ?? chain.shortcuts.warnings[`sound:${sound.id}`] ?? null) : null,
  );

  // Another sound starts from a clean field.
  $effect(() => {
    void sound.id;
    recording = false;
    error = null;
    outcomeWarning = null;
  });

  async function commit(binding: string | null) {
    recording = false;
    saving = true;
    error = null;
    const result = await soundboard.setShortcut(sound.id, binding);
    saving = false;
    if (result.ok) outcomeWarning = result.value.warning;
    else error = result.error;
  }
</script>

<ShortcutRow
  compact
  label=""
  binding={sound.shortcut}
  {recording}
  busy={saving}
  {warning}
  error={error ? errorLabel(error) : null}
  recordText={t("soundboard.shortcut.record")}
  cancelText={t("common.cancel")}
  recordingText={t("soundboard.shortcut.recording")}
  recordingHintText={t("soundboard.shortcut.recording_hint")}
  unboundText={t("soundboard.shortcut.unbound")}
  recordAriaLabel={t("soundboard.shortcut.record")}
  clearAriaLabel={t("soundboard.shortcut.clear")}
  warningLabel={t("soundboard.shortcut.warning_label")}
  onrecord={() => {
    error = null;
    recording = true;
  }}
  oncancel={() => {
    recording = false;
  }}
  oncommit={(next) => void commit(next)}
  onclear={() => void commit(null)}
/>
