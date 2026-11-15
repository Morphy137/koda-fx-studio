<script lang="ts">
  // The dialog that names a character voice: "save current voice" and "rename".
  import { characterEntryLabel, characters, errorLabel, type ServiceError } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Button, Modal, TextField, toast } from "$lib/ui";
  import { characterDialog } from "./character-dialog.svelte";

  const MAX_NAME_LENGTH = 48;
  const NAME_CONFLICT_CODE = "audio.preset_name_conflict";
  const NAME_INVALID_CODE = "audio.invalid_preset_name";

  let name = $state("");
  let error = $state<ServiceError | null>(null);
  let busy = $state(false);
  let field: HTMLInputElement | undefined = $state();

  const renaming = $derived(characterDialog.mode === "rename");
  const title = $derived(
    renaming ? t("effects.characters.rename_title") : t("effects.characters.save_title"),
  );

  // Every opening starts from a clean field (the current name when renaming).
  $effect(() => {
    if (!characterDialog.open) return;
    name = characterDialog.target ? characterEntryLabel(characterDialog.target) : "";
    error = null;
  });

  /** The backend's name errors are worded for presets; characters get their own wording. */
  function fieldError(failure: ServiceError): string {
    if (failure.code === NAME_CONFLICT_CODE) return t("effects.characters.name_conflict");
    if (failure.code === NAME_INVALID_CODE) return t("effects.characters.name_invalid");
    return errorLabel(failure);
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    if (busy) return;
    busy = true;
    const target = characterDialog.target;
    const result =
      renaming && target ? await characters.rename(target.id, name) : await characters.save(name);
    busy = false;
    if (!result.ok) {
      error = result.error;
      return;
    }
    toast.ok(
      t(renaming ? "effects.characters.renamed" : "effects.characters.saved", {
        name: characterEntryLabel(result.value),
      }),
    );
    characterDialog.open = false;
  }
</script>

<Modal
  bind:open={characterDialog.open}
  {title}
  size="sm"
  hue="accent"
  closeLabel={t("common.close")}
  initialFocus={() => field}
>
  <form id="character-name-form" onsubmit={submit}>
    <TextField
      bind:value={name}
      bind:inputElement={field}
      label={t("effects.characters.name_label")}
      placeholder={t("effects.characters.name_placeholder")}
      maxlength={MAX_NAME_LENGTH}
      autocomplete="off"
      error={error ? fieldError(error) : false}
    />
  </form>
  {#snippet footer()}
    <Button variant="soft" hue="neutral" onclick={() => (characterDialog.open = false)}>
      {t("common.cancel")}
    </Button>
    <Button type="submit" form="character-name-form" icon="check" loading={busy}>
      {t("common.save")}
    </Button>
  {/snippet}
</Modal>
