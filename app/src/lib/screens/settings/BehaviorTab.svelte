<script lang="ts">
  // Behaviour: launch and window switches. Each saves at once through the backend.
  import { engine, preferences, type BehaviorSettings } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Icon, Panel, Toggle, hueStyle, staggerIn, type Hue, type IconName } from "$lib/ui";

  interface Row {
    key: keyof BehaviorSettings;
    icon: IconName;
    hue: Hue;
    labelKey: string;
    hintKey?: string;
    /** Greyed out while this behaviour switch is off. */
    requires?: keyof BehaviorSettings;
  }

  const ICON_SIZE = 24;
  const ROWS: Row[] = [
    {
      key: "launch_at_login",
      icon: "power",
      hue: "yellow",
      labelKey: "settings.behavior.launch_at_login",
      hintKey: "settings.behavior.launch_at_login_hint",
    },
    { key: "start_engine_on_launch", icon: "play", hue: "green", labelKey: "settings.behavior.start_engine" },
    {
      key: "resume_engine_state",
      icon: "refresh",
      hue: "green",
      labelKey: "settings.behavior.resume_engine_state",
      hintKey: "settings.behavior.resume_engine_state_hint",
      requires: "start_engine_on_launch",
    },
    {
      key: "close_to_tray",
      icon: "tray",
      hue: "blue",
      labelKey: "settings.behavior.close_to_tray",
      hintKey: "settings.behavior.close_to_tray_hint",
    },
    { key: "start_minimized", icon: "window-minimize", hue: "purple", labelKey: "settings.behavior.start_minimized" },
    {
      key: "silence_soundboard_when_muted",
      icon: "microphone-off",
      hue: "red",
      labelKey: "mute_sync.silence_soundboard",
    },
  ];
</script>

<ul class="rows" role="list">
  {#each ROWS as row, index (row.key)}
    <li use:staggerIn={{ index }}>
      <Panel padding="md">
        <div class="row">
          <span class="block" style={hueStyle(row.hue)} aria-hidden="true"><Icon name={row.icon} size={ICON_SIZE} /></span>
          <span class="label">
            <span class="display">{t(row.labelKey)}</span>
            {#if row.hintKey}<span class="hint">{t(row.hintKey)}</span>{/if}
          </span>
          <Toggle
            hue={row.hue}
            disabled={row.requires !== undefined && !preferences.behavior[row.requires]}
            checked={preferences.behavior[row.key]}
            aria-label={t(row.labelKey)}
            onchange={(checked) => void preferences.updateBehavior({ [row.key]: checked })}
          />
        </div>
      </Panel>
    </li>
  {/each}
  <li use:staggerIn={{ index: ROWS.length }}>
    <Panel padding="md">
      <div class="row">
        <span class="block" style={hueStyle("orange")} aria-hidden="true"><Icon name="headphones" size={ICON_SIZE} /></span>
        <span class="label">
          <span class="display">{t("feedback.auto_duck.label")}</span>
        </span>
        <Toggle
          hue="orange"
          checked={engine.settings.feedback_auto_duck}
          aria-label={t("feedback.auto_duck.label")}
          onchange={(checked) => void engine.setFeedbackAutoDuck(checked)}
        />
      </div>
    </Panel>
  </li>
</ul>

<style>
  .rows {
    display: grid;
    gap: var(--s-3);
    max-width: 560px;
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .row {
    display: flex;
    align-items: center;
    gap: var(--s-4);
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

  .hint {
    color: var(--ink-soft);
    font-size: var(--fs-sm);
  }

</style>
