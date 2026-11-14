<script lang="ts">
  // The dialog that names a preset: "save current as…" and "rename". Mounted once in the shell.
  import { errorLabel, presets, presetEntryLabel, type ServiceError } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Button, Modal, TextField, toast } from "$lib/ui";
  import { presetDialog } from "./preset-dialog.svelte";

  const MAX_NAME_LENGTH = 48;

  let name = $state("");
  let error = $state<ServiceError | null>(null);
  let busy = $state(false);
  let field: HTMLInputElement | undefined = $state();

  const renaming = $derived(presetDialog.mode === "rename");
  const title = $derived(renaming ? t("presets.rename_title") : t("presets.save_title"));

  // Every opening starts from a clean field (the current name when renaming).
  $effect(() => {
    if (!presetDialog.open) return;
    name = presetDialog.target ? presetEntryLabel(presetDialog.target) : "";
    error = null;
  });

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    if (busy) return;
    busy = true;
    const target = presetDialog.target;
    const result =
      renaming && target ? await presets.rename(target.id, name) : await presets.save(name);
    busy = false;
    if (!result.ok) {
      error = result.error;
      return;
    }
    toast.ok(t(renaming ? "presets.renamed" : "presets.saved", { name: presetEntryLabel(result.value) }));
    presetDialog.open = false;
  }
</script>

<Modal
  bind:open={presetDialog.open}
  {title}
  size="sm"
  hue="accent"
  closeLabel={t("common.close")}
  initialFocus={() => field}
>
  <form id="preset-name-form" onsubmit={submit}>
    <TextField
      bind:value={name}
      bind:inputElement={field}
      label={t("presets.name_label")}
      placeholder={t("presets.name_placeholder")}
      maxlength={MAX_NAME_LENGTH}
      autocomplete="off"
      error={error ? errorLabel(error) : false}
    />
  </form>
  {#snippet footer()}
    <Button variant="soft" hue="neutral" onclick={() => (presetDialog.open = false)}>{t("common.cancel")}</Button>
    <Button type="submit" form="preset-name-form" icon="check" loading={busy}>{t("common.save")}</Button>
  {/snippet}
</Modal>
