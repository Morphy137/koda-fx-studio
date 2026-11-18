<script lang="ts">
  import ColorSwatchPicker from "$lib/ui/primitives/ColorSwatchPicker.svelte";
  import SegmentedControl from "$lib/ui/primitives/SegmentedControl.svelte";
  import Select from "$lib/ui/primitives/Select.svelte";
  import {
    ACCENTS,
    MOTION_PREFERENCES,
    THEMES,
    appearance,
    setAppearance,
    type AccentId,
    type MotionPreference,
    type ThemeId,
  } from "$lib/ui/theme.svelte";

  const THEME_NAMES: Record<ThemeId, string> = {
    "retro-cream": "Retro Cream",
    "midnight-mod": "Midnight Mod",
    "mint-soda": "Mint Soda",
    "sunset-tape": "Sunset Tape",
    "mono-ink": "Mono Ink",
  };

  const themeOptions = THEMES.map((id) => ({ value: id, label: THEME_NAMES[id] }));
  const accentOptions = ACCENTS.map((id) => ({ value: id, label: id }));
  const motionOptions = MOTION_PREFERENCES.map((id) => ({ value: id, label: id }));
</script>

<header class="toolbar">
  <h1 class="display">Primitives</h1>
  <Select
    aria-label="Theme"
    value={appearance.theme}
    options={themeOptions}
    onchange={(value) => setAppearance({ theme: value as ThemeId })}
  />
  <ColorSwatchPicker
    aria-label="Accent"
    value={appearance.accent}
    options={accentOptions}
    onchange={(value) => setAppearance({ accent: value as AccentId })}
  />
  <SegmentedControl
    aria-label="Motion"
    size="sm"
    value={appearance.motion}
    options={motionOptions}
    onchange={(value) => setAppearance({ motion: value as MotionPreference })}
  />
</header>

<style>
  .toolbar {
    position: sticky;
    top: 0;
    z-index: 50;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-5);
    margin: 0 calc(var(--s-5) * -1) var(--s-5);
    padding: var(--s-3) var(--s-5) var(--s-4);
    background: var(--bg);
    box-shadow: 0 var(--lift-2) 0 var(--shadow-color);
  }

  .toolbar h1 {
    margin-right: auto;
    font-size: var(--fs-2xl);
  }
</style>
