<script lang="ts">
  // Appearance: the theme as a grid of live previews, the accent as swatches and the motion
  // preference. Every change applies at once with the colour cross-fade and is persisted by the
  // preferences store (it listens to the appearance store).
  import { t } from "$lib/i18n/index.svelte";
  import {
    ACCENTS,
    CUSTOM_ACCENT,
    ColorSwatchPicker,
    MOTION_PREFERENCES,
    Panel,
    SegmentedControl,
    THEMES,
    ThemePreviewCard,
    appearance,
    setAppearance,
    staggerIn,
    type AccentId,
    type MotionPreference,
    type ThemeId,
  } from "$lib/ui";

  const accentOptions = $derived(ACCENTS.map((id) => ({ value: id, label: t(`ui.accent.${id}`) })));
  const customAccent = $derived({
    value: CUSTOM_ACCENT,
    color: appearance.customAccent,
    label: t("ui.accent.custom"),
    onpick: (color: string) => setAppearance({ accent: CUSTOM_ACCENT, customAccent: color }),
  });
  const motionOptions = $derived(MOTION_PREFERENCES.map((id) => ({ value: id, label: t(`ui.motion.${id}`) })));
</script>

<div class="tab">
  <section aria-labelledby="theme-title">
    <h2 id="theme-title" class="display">{t("settings.theme")}</h2>
    <ul class="themes" role="list">
      {#each THEMES as id, index (id)}
        <li use:staggerIn={{ index }}>
          <ThemePreviewCard
            theme={id}
            accent={appearance.accent}
            label={t(`ui.theme.${id}`)}
            selected={appearance.theme === id}
            onclick={() => setAppearance({ theme: id as ThemeId })}
          />
        </li>
      {/each}
    </ul>
  </section>

  <div class="pair">
    <Panel padding="lg" aria-labelledby="accent-title">
      <h2 id="accent-title" class="display heading">{t("settings.accent")}</h2>
      <ColorSwatchPicker
        aria-label={t("settings.accent")}
        value={appearance.accent}
        options={accentOptions}
        custom={customAccent}
        onchange={(value) => setAppearance({ accent: value as AccentId })}
      />
    </Panel>
    <Panel padding="lg" aria-labelledby="motion-title">
      <h2 id="motion-title" class="display heading">{t("settings.motion")}</h2>
      <SegmentedControl
        aria-label={t("settings.motion")}
        value={appearance.motion}
        options={motionOptions}
        onchange={(value) => setAppearance({ motion: value as MotionPreference })}
      />
    </Panel>
  </div>
</div>

<style>
  .tab {
    display: grid;
    gap: var(--s-5);
  }

  .heading {
    margin-bottom: var(--s-3);
  }

  .themes {
    display: grid;
    /* Fixed-width tracks: the previews keep their size and wrap instead of stretching. */
    grid-template-columns: repeat(auto-fill, var(--theme-card-w));
    --theme-card-w: 176px;
    gap: var(--s-4);
    margin: var(--s-3) 0 0;
    padding: 0 0 var(--lift-3);
    list-style: none;
  }

  .themes :global(button) {
    width: 100%;
  }

  .pair {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(260px, 1fr));
    gap: var(--s-4);
  }
</style>
