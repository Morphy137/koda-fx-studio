<script lang="ts">
  // Settings, grouped in tabs: Appearance, Language, Behaviour, Presets, App profiles, Shortcuts
  // and About.
  import { t } from "$lib/i18n/index.svelte";
  import PageHeader from "$lib/shell/PageHeader.svelte";
  import { Tabs, type TabItem } from "$lib/ui";
  import AboutTab from "./AboutTab.svelte";
  import AppearanceTab from "./AppearanceTab.svelte";
  import AppProfilesTab from "./AppProfilesTab.svelte";
  import BehaviorTab from "./BehaviorTab.svelte";
  import LanguageTab from "./LanguageTab.svelte";
  import PresetsTab from "./PresetsTab.svelte";
  import ShortcutsTab from "./ShortcutsTab.svelte";

  let tab = $state("appearance");

  const tabs = $derived<TabItem[]>([
    { value: "appearance", label: t("settings.tabs.appearance"), icon: "palette" },
    { value: "language", label: t("settings.tabs.language"), icon: "globe" },
    { value: "behavior", label: t("settings.tabs.behavior"), icon: "sliders" },
    { value: "presets", label: t("settings.tabs.presets"), icon: "save" },
    { value: "app_profiles", label: t("settings.tabs.app_profiles"), icon: "bolt" },
    { value: "shortcuts", label: t("settings.tabs.shortcuts"), icon: "keyboard" },
    { value: "about", label: t("settings.tabs.about"), icon: "info" },
  ]);
</script>

<div class="settings">
  <PageHeader title={t("nav.settings")} icon="gear" hue="ink" />
  <div data-tour="settings">
  <Tabs bind:value={tab} {tabs} aria-label={t("nav.settings")}>
    {#snippet panel(current)}
      <div class="panel">
        {#if current === "appearance"}
          <AppearanceTab />
        {:else if current === "language"}
          <LanguageTab />
        {:else if current === "behavior"}
          <BehaviorTab />
        {:else if current === "presets"}
          <PresetsTab />
        {:else if current === "app_profiles"}
          <AppProfilesTab />
        {:else if current === "shortcuts"}
          <ShortcutsTab />
        {:else}
          <AboutTab />
        {/if}
      </div>
    {/snippet}
  </Tabs>
  </div>
</div>

<style>
  .settings {
    display: grid;
    /* minmax(0, …): the fixed-width theme tracks must wrap, not widen the page. */
    grid-template-columns: minmax(0, 1fr);
    gap: var(--s-5);
  }

  .panel {
    padding-top: var(--s-5);
  }
</style>
