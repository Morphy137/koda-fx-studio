<script lang="ts">
  // Global keyboard shortcuts settings tab: modular collapsible categories across Audio & Engine,
  // Voice Presets, Voice Filters, Voice Effects & Characters, Individual FX Modules, and Soundboard,
  // with cross-category search filtering, conflict validation, OS warnings, and Reset to defaults.
  import {
    chain,
    characterEntryLabel,
    characters,
    cloneShortcutBindings,
    errorLabel,
    isFxModule,
    moduleLabel,
    presetEntryLabel,
    presets,
    shortcutActionDescription,
    shortcutActionLabel,
    soundboard,
    type ServiceError,
    type ShortcutAction,
  } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import {
    Badge,
    Button,
    Callout,
    Collapsible,
    EmptyState,
    Icon,
    Panel,
    SearchField,
    ShortcutRow,
    type IconName,
  } from "$lib/ui";

  type CategoryId = "audio" | "presets" | "filters" | "effects" | "fx_modules" | "soundboard";

  type ShortcutTarget =
    | { kind: "action"; action: ShortcutAction }
    | { kind: "map"; map: "modules" | "presets" | "characters"; id: string }
    | { kind: "sound"; id: string };

  interface ShortcutRowItem {
    key: string;
    label: string;
    description?: string;
    binding: string | null;
    warning: string | null;
    target: ShortcutTarget;
  }

  interface ShortcutCategory {
    id: CategoryId;
    icon: IconName;
    title: string;
    rows: ShortcutRowItem[];
    activeCount: number;
    emptyHint?: string;
  }

  const HEADER_ICON_SIZE = 20;
  const SECTION_ICON_SIZE = 18;

  const AUDIO_ACTIONS: readonly ShortcutAction[] = [
    "toggle_engine",
    "toggle_mute",
    "toggle_hw_mute",
    "toggle_monitor",
    "toggle_stream_mode",
  ];
  const PRESET_ACTIONS: readonly ShortcutAction[] = ["next_preset", "prev_preset"];
  const EFFECT_ACTIONS: readonly ShortcutAction[] = [
    "toggle_fx",
    "hold_fx",
    "next_character",
    "prev_character",
    "radio_ptt",
    "bleep",
  ];
  const SOUNDBOARD_ACTIONS: readonly ShortcutAction[] = ["stop_all_sounds"];

  let searchQuery = $state("");
  let recordingKey = $state<string | null>(null);
  let saving = $state(false);
  let resetting = $state(false);
  let validationError = $state<ServiceError | null>(null);
  let soundWarnings = $state<Record<string, string>>({});

  let manualOpen = $state<Record<CategoryId, boolean>>({
    audio: true,
    presets: false,
    filters: false,
    effects: false,
    fx_modules: false,
    soundboard: false,
  });
  let searchOpen = $state<Partial<Record<CategoryId, boolean>>>({});
  let lastQuery = "";

  const bindings = $derived(chain.shortcuts.bindings);
  const warnings = $derived(chain.shortcuts.warnings);
  const normalizedQuery = $derived(searchQuery.trim().toLowerCase());

  const filterModules = $derived(
    chain.modules.filter((module) => !isFxModule(module.id) && module.enabled !== null),
  );

  function coreRow(action: ShortcutAction): ShortcutRowItem {
    return {
      key: `action:${action}`,
      label: shortcutActionLabel(action),
      description: shortcutActionDescription(action) ?? undefined,
      binding: bindings[action],
      warning: warnings[action] ?? null,
      target: { kind: "action", action },
    };
  }

  function countActive(rows: readonly ShortcutRowItem[]): number {
    return rows.reduce((total, row) => total + (row.binding !== null ? 1 : 0), 0);
  }

  const categories = $derived.by<ShortcutCategory[]>(() => {
    const audioRows = AUDIO_ACTIONS.map(coreRow);

    const presetRows: ShortcutRowItem[] = [
      ...PRESET_ACTIONS.map(coreRow),
      ...presets.entries.map((entry) => ({
        key: `preset:${entry.id}`,
        label: presetEntryLabel(entry),
        description: t("effects.shortcuts.dynamic.preset_desc"),
        binding: bindings.presets[entry.id] ?? null,
        warning: warnings[`preset:${entry.id}`] ?? null,
        target: { kind: "map", map: "presets", id: entry.id } as const,
      })),
    ];

    const filterRows: ShortcutRowItem[] = filterModules.map((module) => ({
      key: `filter:${module.id}`,
      label: moduleLabel(module.id),
      description: t("effects.shortcuts.dynamic.filter_desc"),
      binding: bindings.modules[module.id] ?? null,
      warning: warnings[`module:${module.id}`] ?? null,
      target: { kind: "map", map: "modules", id: module.id },
    }));

    const effectRows: ShortcutRowItem[] = [
      ...EFFECT_ACTIONS.map(coreRow),
      ...characters.entries.map((entry) => ({
        key: `character:${entry.id}`,
        label: characterEntryLabel(entry),
        description:
          entry.id === "none"
            ? t("effects.shortcuts.dynamic.character_clean_desc")
            : t("effects.shortcuts.dynamic.character_desc"),
        binding: bindings.characters[entry.id] ?? null,
        warning: warnings[`character:${entry.id}`] ?? null,
        target: { kind: "map", map: "characters", id: entry.id } as const,
      })),
    ];

    const fxModuleRows: ShortcutRowItem[] = chain.fxModules.map((module) => ({
      key: `fx:${module.id}`,
      label: moduleLabel(module.id),
      description: t("effects.shortcuts.dynamic.fx_module_desc"),
      binding: bindings.modules[module.id] ?? null,
      warning: warnings[`module:${module.id}`] ?? null,
      target: { kind: "map", map: "modules", id: module.id },
    }));

    const soundboardRows: ShortcutRowItem[] = [
      ...SOUNDBOARD_ACTIONS.map(coreRow),
      ...soundboard.sounds.map((sound) => ({
        key: `sound:${sound.id}`,
        label: sound.name,
        description: t("effects.shortcuts.dynamic.sound_desc"),
        binding: sound.shortcut,
        warning: sound.shortcut ? (soundWarnings[sound.id] ?? warnings[`sound:${sound.id}`] ?? null) : null,
        target: { kind: "sound", id: sound.id } as const,
      })),
    ];

    return [
      {
        id: "audio",
        icon: "microphone",
        title: t("effects.shortcuts.categories.audio"),
        rows: audioRows,
        activeCount: countActive(audioRows),
      },
      {
        id: "presets",
        icon: "save",
        title: t("effects.shortcuts.categories.presets"),
        rows: presetRows,
        activeCount: countActive(presetRows),
      },
      {
        id: "filters",
        icon: "sliders",
        title: t("effects.shortcuts.categories.filters"),
        rows: filterRows,
        activeCount: countActive(filterRows),
        emptyHint: filterRows.length === 0 ? t("effects.shortcuts.filters_empty_hint") : undefined,
      },
      {
        id: "effects",
        icon: "wand",
        title: t("effects.shortcuts.categories.effects"),
        rows: effectRows,
        activeCount: countActive(effectRows),
      },
      {
        id: "fx_modules",
        icon: "fx-master",
        title: t("effects.shortcuts.categories.fx_modules"),
        rows: fxModuleRows,
        activeCount: countActive(fxModuleRows),
        emptyHint: fxModuleRows.length === 0 ? t("effects.shortcuts.fx_modules_empty_hint") : undefined,
      },
      {
        id: "soundboard",
        icon: "pads",
        title: t("effects.shortcuts.categories.soundboard"),
        rows: soundboardRows,
        activeCount: countActive(soundboardRows),
        emptyHint: soundboard.sounds.length === 0 ? t("effects.shortcuts.soundboard_empty_hint") : undefined,
      },
    ];
  });

  function rowMatches(row: ShortcutRowItem, categoryTitle: string, query: string): boolean {
    if (!query) return true;
    return (
      row.label.toLowerCase().includes(query) ||
      (row.description?.toLowerCase().includes(query) ?? false) ||
      (row.binding?.toLowerCase().includes(query) ?? false) ||
      categoryTitle.toLowerCase().includes(query)
    );
  }

  const visibleCategories = $derived.by<ShortcutCategory[]>(() => {
    if (!normalizedQuery) return categories;
    const filtered: ShortcutCategory[] = [];
    for (const category of categories) {
      const rows = category.rows.filter((row) => rowMatches(row, category.title, normalizedQuery));
      if (rows.length > 0) {
        filtered.push({ ...category, rows });
      }
    }
    return filtered;
  });

  $effect(() => {
    const query = normalizedQuery;
    if (query === lastQuery) return;
    lastQuery = query;
    if (!query) {
      searchOpen = {};
      return;
    }
    const next: Partial<Record<CategoryId, boolean>> = {};
    for (const category of visibleCategories) {
      next[category.id] = true;
    }
    searchOpen = next;
  });

  function isCategoryOpen(id: CategoryId): boolean {
    return normalizedQuery ? (searchOpen[id] ?? true) : manualOpen[id];
  }

  function handleCategoryToggle(category: ShortcutCategory, open: boolean) {
    if (normalizedQuery) {
      searchOpen = { ...searchOpen, [category.id]: open };
    } else {
      manualOpen = { ...manualOpen, [category.id]: open };
    }
    if (!open && recordingKey && category.rows.some((row) => row.key === recordingKey)) {
      recordingKey = null;
    }
  }

  function startRecording(key: string) {
    validationError = null;
    recordingKey = key;
  }

  function stopRecording() {
    recordingKey = null;
  }

  async function commitTarget(target: ShortcutTarget, binding: string | null) {
    recordingKey = null;
    saving = true;
    validationError = null;

    if (target.kind === "sound") {
      const result = await soundboard.setShortcut(target.id, binding);
      saving = false;
      if (result.ok) {
        if (result.value.warning) {
          soundWarnings = { ...soundWarnings, [target.id]: result.value.warning };
        } else {
          const { [target.id]: _removed, ...rest } = soundWarnings;
          soundWarnings = rest;
        }
      } else {
        validationError = result.error;
      }
      return;
    }

    const next = cloneShortcutBindings(bindings);
    if (target.kind === "action") {
      next[target.action] = binding;
    } else {
      const map = next[target.map];
      if (binding === null) delete map[target.id];
      else map[target.id] = binding;
    }

    const result = await chain.updateShortcuts(next);
    saving = false;
    if (!result.ok) {
      validationError = result.error;
    }
  }

  async function handleReset() {
    recordingKey = null;
    validationError = null;
    soundWarnings = {};
    resetting = true;
    await chain.resetShortcuts();
    resetting = false;
  }
</script>

<div class="tab">
  <Panel padding="lg">
    <div class="header">
      <div class="title-group">
        <span class="icon-badge" aria-hidden="true"><Icon name="keyboard" size={HEADER_ICON_SIZE} /></span>
        <div class="title-copy">
          <h2 class="display">{t("effects.shortcuts.title")}</h2>
          <p class="subtitle">{t("effects.shortcuts.subtitle")}</p>
        </div>
      </div>

      <Button
        variant="soft"
        hue="neutral"
        size="sm"
        icon="refresh"
        loading={resetting}
        disabled={saving}
        onclick={() => void handleReset()}
      >
        {t("effects.shortcuts.reset")}
      </Button>
    </div>

    <div class="search-bar">
      <SearchField
        bind:value={searchQuery}
        placeholder={t("effects.shortcuts.search_placeholder")}
        label={t("effects.shortcuts.search_label")}
        clearLabel={t("effects.shortcuts.search_clear")}
      />
    </div>

    {#if validationError}
      <div class="error-banner">
        <Callout variant="danger" icon="error">{errorLabel(validationError)}</Callout>
      </div>
    {/if}
  </Panel>

  {#if visibleCategories.length === 0}
    <Panel padding="lg">
      <EmptyState
        icon="search"
        hue="neutral"
        title={t("effects.shortcuts.search_empty_title")}
        description={t("effects.shortcuts.search_empty_hint")}
      />
    </Panel>
  {:else}
    <div class="sections">
      {#each visibleCategories as category (category.id)}
        <Collapsible
          variant="card"
          open={isCategoryOpen(category.id)}
          onchange={(open) => handleCategoryToggle(category, open)}
        >
          {#snippet trigger()}
            <div class="section-trigger">
              <span class="section-icon" aria-hidden="true">
                <Icon name={category.icon} size={SECTION_ICON_SIZE} />
              </span>
              <span class="display-sm section-title">{category.title}</span>
              <span class="section-badge">
                <Badge
                  hue={category.activeCount > 0 ? "accent" : "neutral"}
                  variant="soft"
                  size="sm"
                  aria-label={t("effects.shortcuts.active_count", { count: category.activeCount })}
                >
                  {category.activeCount}
                </Badge>
              </span>
            </div>
          {/snippet}

          <div class="section-body">
            {#if category.rows.length > 0}
              <ul class="rows" role="list">
                {#each category.rows as row (row.key)}
                  <li>
                    <ShortcutRow
                      label={row.label}
                      description={row.description}
                      binding={row.binding}
                      recording={recordingKey === row.key}
                      busy={saving || resetting}
                      warning={row.warning}
                      recordText={t("effects.shortcuts.record")}
                      cancelText={t("common.cancel")}
                      recordingText={t("effects.shortcuts.recording")}
                      recordingHintText={t("effects.shortcuts.recording_hint")}
                      unboundText={t("effects.shortcuts.unbound")}
                      recordAriaLabel={t("effects.shortcuts.record_label", { action: row.label })}
                      clearAriaLabel={t("effects.shortcuts.clear_label", { action: row.label })}
                      warningLabel={t("effects.shortcuts.warning_label")}
                      onrecord={() => startRecording(row.key)}
                      oncancel={stopRecording}
                      oncommit={(next) => void commitTarget(row.target, next)}
                      onclear={() => void commitTarget(row.target, null)}
                    />
                  </li>
                {/each}
              </ul>
            {/if}

            {#if category.emptyHint && !normalizedQuery}
              <p class="empty-hint">{category.emptyHint}</p>
            {/if}
          </div>
        </Collapsible>
      {/each}
    </div>
  {/if}
</div>

<style>
  .tab {
    display: grid;
    gap: var(--s-4);
    max-width: 840px;
    min-width: 0;
  }

  .header {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--s-3);
    margin-bottom: var(--s-4);
  }

  .title-group {
    display: flex;
    align-items: center;
    gap: var(--s-3);
    min-width: 0;
  }

  .title-copy {
    min-width: 0;
  }

  .icon-badge {
    display: grid;
    flex: none;
    place-items: center;
    width: 40px;
    height: 40px;
    border-radius: var(--r-md);
    background: var(--surface-2);
    color: var(--ink);
    box-shadow: 0 var(--lift-1) 0 var(--shadow-color);
  }

  .subtitle {
    font-size: var(--fs-sm);
    color: var(--ink-soft);
  }

  .search-bar {
    max-width: 420px;
  }

  .error-banner {
    margin-top: var(--s-4);
  }

  .sections {
    display: grid;
    gap: var(--s-3);
    min-width: 0;
  }

  .section-trigger {
    display: flex;
    flex: 1;
    align-items: center;
    gap: var(--s-3);
    min-width: 0;
  }

  .section-icon {
    display: grid;
    flex: none;
    place-items: center;
    width: 28px;
    height: 28px;
    border-radius: var(--r-sm);
    background: var(--surface-2);
    color: var(--ink);
  }

  .section-title {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--ink);
  }

  .section-badge {
    flex: none;
    margin-inline-start: auto;
    margin-inline-end: var(--s-2);
  }

  .section-body {
    display: grid;
    gap: var(--s-3);
  }

  .rows {
    display: grid;
    gap: var(--s-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .empty-hint {
    font-size: var(--fs-sm);
    color: var(--ink-soft);
  }
</style>
