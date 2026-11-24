<script lang="ts">
  // Per-app profiles: the feature switch and the rules, highest priority first. Each change saves
  // at once; the backend watches the running programs and switches the voice.
  import { appProfiles, characters, presets, type AppProfileRule } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { presetLook, voiceLook } from "$lib/screens/cards/card-appearance";
  import { Badge, Button, EmptyState, Icon, IconButton, Panel, Toggle, confirmDialog, hueStyle, staggerIn } from "$lib/ui";
  import AppProfileRuleModal from "./AppProfileRuleModal.svelte";

  const ICON_SIZE = 24;

  let editorOpen = $state(false);
  let editing = $state<AppProfileRule | null>(null);

  const rules = $derived(appProfiles.config.rules);

  function presetName(id: string): string {
    const entry = presets.find(id);
    return entry ? presetLook(entry).name : t("settings.app_profiles.missing_preset");
  }

  function characterName(id: string): string | null {
    const entry = characters.find(id);
    return entry ? voiceLook(entry).name : null;
  }

  function summary(rule: AppProfileRule): string {
    const character = rule.character ? characterName(rule.character) : null;
    return character
      ? t("settings.app_profiles.summary_with_character", { preset: presetName(rule.preset), character })
      : presetName(rule.preset);
  }

  function openEditor(rule: AppProfileRule | null) {
    editing = rule;
    editorOpen = true;
  }

  async function remove(rule: AppProfileRule) {
    const confirmed = await confirmDialog({
      title: t("settings.app_profiles.delete_title"),
      message: t("settings.app_profiles.delete_message", { process: rule.process }),
      confirmLabel: t("settings.app_profiles.delete"),
      cancelLabel: t("common.cancel"),
      danger: true,
    });
    if (confirmed) await appProfiles.remove(rule.id);
  }
</script>

<div class="tab">
  <Panel padding="md">
    <div class="row">
      <span class="block" style={hueStyle("purple")} aria-hidden="true"><Icon name="bolt" size={ICON_SIZE} /></span>
      <span class="label">
        <span class="display">{t("settings.app_profiles.enable")}</span>
        <span class="hint">{t("settings.app_profiles.enable_hint")}</span>
      </span>
      <Toggle
        hue="purple"
        checked={appProfiles.config.enabled}
        aria-label={t("settings.app_profiles.enable")}
        onchange={(checked) => void appProfiles.setEnabled(checked)}
      />
    </div>
  </Panel>

  <div class="toolbar">
    <Button icon="plus" onclick={() => openEditor(null)}>{t("settings.app_profiles.add")}</Button>
    {#if rules.length > 1}
      <span class="hint">{t("settings.app_profiles.priority_hint")}</span>
    {/if}
  </div>

  {#if rules.length === 0}
    <Panel padding="lg">
      <EmptyState
        icon="bolt"
        hue="purple"
        title={t("settings.app_profiles.empty_title")}
        description={t("settings.app_profiles.empty_hint")}
      />
    </Panel>
  {:else}
    <ul class="rules" role="list" aria-label={t("settings.app_profiles.rules")}>
      {#each rules as rule, index (rule.id)}
        {@const active = appProfiles.status?.rule_id === rule.id}
        <li use:staggerIn={{ index }}>
          <Panel padding="md">
            <div class="row" class:off={!rule.enabled || !appProfiles.config.enabled}>
              <Toggle
                size="sm"
                hue="purple"
                checked={rule.enabled}
                aria-label={t("settings.app_profiles.rule_enabled", { process: rule.process })}
                onchange={(checked) => void appProfiles.upsert({ ...rule, enabled: checked })}
              />
              <span class="label">
                <span class="process">
                  <span class="name">{rule.process}</span>
                  {#if active}
                    <Badge size="sm" hue="purple" dot>
                      {t(appProfiles.status?.overridden ? "settings.app_profiles.overridden" : "settings.app_profiles.active")}
                    </Badge>
                  {/if}
                </span>
                <span class="hint">
                  {t(rule.trigger === "foreground" ? "settings.app_profiles.when_foreground" : "settings.app_profiles.when_running")}
                  · {summary(rule)}
                </span>
              </span>
              <span class="actions">
                <IconButton
                  icon="arrow-up"
                  size="sm"
                  variant="ghost"
                  label={t("settings.app_profiles.move_up")}
                  disabled={index === 0}
                  onclick={() => void appProfiles.move(rule.id, -1)}
                />
                <IconButton
                  icon="arrow-down"
                  size="sm"
                  variant="ghost"
                  label={t("settings.app_profiles.move_down")}
                  disabled={index === rules.length - 1}
                  onclick={() => void appProfiles.move(rule.id, 1)}
                />
                <IconButton icon="pencil" size="sm" variant="ghost" label={t("settings.app_profiles.edit")} onclick={() => openEditor(rule)} />
                <IconButton
                  icon="trash"
                  size="sm"
                  variant="ghost"
                  hue="danger"
                  label={t("settings.app_profiles.delete")}
                  onclick={() => void remove(rule)}
                />
              </span>
            </div>
          </Panel>
        </li>
      {/each}
    </ul>
  {/if}
</div>

<AppProfileRuleModal bind:open={editorOpen} rule={editing} />

<style>
  .tab {
    display: grid;
    gap: var(--s-4);
    max-width: 720px;
  }

  .toolbar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-3);
  }

  .rules {
    display: grid;
    gap: var(--s-3);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .row {
    display: flex;
    align-items: center;
    gap: var(--s-4);
  }

  .row.off .label {
    opacity: 0.6;
  }

  .block {
    display: grid;
    flex: none;
    place-items: center;
    width: 44px;
    height: 44px;
    border-radius: var(--r-md);
    background: var(--c);
    color: var(--on-c);
    box-shadow: 0 var(--lift-2) 0 var(--c-deep);
  }

  .label {
    display: grid;
    flex: 1;
    gap: var(--s-1);
    min-width: 0;
    font-size: var(--fs-lg);
  }

  .process {
    display: flex;
    align-items: center;
    gap: var(--s-2);
    min-width: 0;
  }

  /* Executable names keep their own case, so no display font here. */
  .name {
    overflow: hidden;
    font-weight: 700;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .hint {
    font-size: var(--fs-sm);
    color: var(--ink-soft);
  }

  .actions {
    display: flex;
    flex: none;
    gap: var(--s-1);
  }
</style>
