<script lang="ts">
  // Adds or edits one per-app profile rule: the program (picked from the running apps or typed),
  // the preset, an optional voice character and when the rule applies.
  import { appProfiles, characters, newRuleId, presets, type AppProfileRule, type ProfileTrigger } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { presetLook, voiceLook } from "$lib/screens/cards/card-appearance";
  import { Button, Chip, IconButton, Modal, SegmentedControl, Select, TextField, type SelectOption } from "$lib/ui";

  interface Props {
    open: boolean;
    /** The rule to edit; `null` adds a new one. */
    rule: AppProfileRule | null;
  }

  /** Select value that leaves the voice character alone. */
  const KEEP_CHARACTER = "";
  const MAX_PROCESS_LENGTH = 260;

  let { open = $bindable(false), rule }: Props = $props();

  let process = $state("");
  let preset = $state<string | null>(null);
  let character = $state<string | null>(KEEP_CHARACTER);
  let trigger = $state<ProfileTrigger>("running");
  let busy = $state(false);
  let submitted = $state(false);
  let field: HTMLInputElement | undefined = $state();

  const processMissing = $derived(process.trim().length === 0);
  const presetOptions = $derived<SelectOption[]>(
    presets.entries.map((entry) => ({ value: entry.id, label: presetLook(entry).name, icon: presetLook(entry).icon })),
  );
  const characterOptions = $derived<SelectOption[]>([
    { value: KEEP_CHARACTER, label: t("settings.app_profiles.keep_character") },
    ...characters.entries.map((entry) => ({ value: entry.id, label: voiceLook(entry).name, icon: voiceLook(entry).icon })),
  ]);
  const triggerOptions = $derived([
    { value: "running", label: t("settings.app_profiles.trigger.running") },
    { value: "foreground", label: t("settings.app_profiles.trigger.foreground") },
  ]);

  // Every opening starts from the rule being edited, or from a blank rule.
  $effect(() => {
    if (!open) return;
    process = rule?.process ?? "";
    preset = rule?.preset ?? presets.entries[0]?.id ?? null;
    character = rule?.character ?? KEEP_CHARACTER;
    trigger = rule?.trigger ?? "running";
    submitted = false;
    void appProfiles.refreshRunningApps();
  });

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    submitted = true;
    if (busy || processMissing || !preset) return;
    busy = true;
    await appProfiles.upsert({
      id: rule?.id ?? newRuleId(),
      process: process.trim(),
      preset,
      character: character || null,
      enabled: rule?.enabled ?? true,
      trigger,
    });
    busy = false;
    open = false;
  }
</script>

<Modal
  bind:open
  title={t(rule ? "settings.app_profiles.edit_title" : "settings.app_profiles.add_title")}
  size="md"
  hue="accent"
  closeLabel={t("common.close")}
  initialFocus={() => field}
>
  <form id="app-profile-rule-form" class="form" onsubmit={submit}>
    <TextField
      bind:value={process}
      bind:inputElement={field}
      label={t("settings.app_profiles.process_label")}
      hint={t("settings.app_profiles.process_hint")}
      placeholder="VALORANT.exe"
      maxlength={MAX_PROCESS_LENGTH}
      autocomplete="off"
      spellcheck={false}
      error={submitted && processMissing ? t("settings.app_profiles.process_required") : false}
    />
    <div class="running">
      <div class="running-head">
        <span class="caption">{t("settings.app_profiles.running_apps")}</span>
        <IconButton
          icon="refresh"
          size="sm"
          variant="ghost"
          label={t("settings.app_profiles.refresh_apps")}
          onclick={() => void appProfiles.refreshRunningApps()}
        />
      </div>
      {#if appProfiles.runningApps.length === 0}
        <span class="caption muted">{t("settings.app_profiles.no_running_apps")}</span>
      {:else}
        <div class="chips">
          {#each appProfiles.runningApps as name (name)}
            <Chip selectable selected={name.toLowerCase() === process.trim().toLowerCase()} onclick={() => (process = name)}>
              {name}
            </Chip>
          {/each}
        </div>
      {/if}
    </div>
    <label class="field">
      <span class="caption">{t("settings.app_profiles.preset_label")}</span>
      <Select bind:value={preset} options={presetOptions} invalid={submitted && !preset} />
    </label>
    <label class="field">
      <span class="caption">{t("settings.app_profiles.character_label")}</span>
      <Select bind:value={character} options={characterOptions} />
    </label>
    <div class="field">
      <span class="caption">{t("settings.app_profiles.trigger_label")}</span>
      <SegmentedControl
        value={trigger}
        options={triggerOptions}
        aria-label={t("settings.app_profiles.trigger_label")}
        onchange={(value) => (trigger = value as ProfileTrigger)}
      />
    </div>
  </form>
  {#snippet footer()}
    <Button variant="soft" hue="neutral" onclick={() => (open = false)}>{t("common.cancel")}</Button>
    <Button type="submit" form="app-profile-rule-form" icon="check" loading={busy}>{t("common.save")}</Button>
  {/snippet}
</Modal>

<style>
  .form {
    display: grid;
    gap: var(--s-4);
  }

  .field,
  .running {
    display: grid;
    gap: var(--s-2);
  }

  .running-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }

  .caption {
    font-size: var(--fs-sm);
    font-weight: 600;
  }

  .muted {
    font-weight: 400;
    color: var(--ink-soft);
  }

  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: var(--s-2);
    max-height: 132px;
    overflow-y: auto;
  }
</style>
