<script lang="ts">
  // Effects Market modal: searchable, filterable catalog of all FX modules paired with a live
  // parameter inspector and automatic monitor-gated audition for effects not yet in the chain.
  import { untrack } from "svelte";
  import {
    chain,
    engine,
    moduleDescription,
    moduleLabel,
    moduleVisual,
    preferences,
    type ModuleView,
    type ModuleVisual,
  } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import {
    Badge,
    Button,
    CardGrid,
    CardTile,
    Checkbox,
    Chip,
    Collapsible,
    EmptyState,
    IconButton,
    InfoPopover,
    Modal,
    ModulePanel,
    Popover,
    RadioGroup,
    SearchField,
    type Hue,
    type IconName,
    type RadioOption,
  } from "$lib/ui";
  import {
    FX_CATEGORIES,
    filterAndSortCatalog,
    fxCatalogMeta,
    groupCatalogByCategory,
    type FxCatalogItem,
    type FxCatalogSort,
    type FxCategory,
  } from "./fx-catalog.js";
  import { fxChainView } from "./fx-chain.svelte";
  import FxModuleControls from "./FxModuleControls.svelte";

  interface Props {
    open?: boolean;
  }

  interface MarketCatalogItem extends FxCatalogItem {
    id: string;
    module: ModuleView;
    visual: ModuleVisual;
  }

  interface MarketShelf {
    key: string;
    title: string;
    tagline: string | null;
    items: MarketCatalogItem[];
  }

  interface StatusChip {
    key: string;
    label: string;
    hue: Hue;
    icon?: IconName;
    clear: () => void;
  }

  let { open = $bindable(false) }: Props = $props();

  let query = $state("");
  let selectedCategories = $state.raw<ReadonlySet<FxCategory>>(new Set());
  let onlyFavorites = $state(false);
  let onlyInstant = $state(false);
  let onlyAvailable = $state(false);
  let onlyInChain = $state(false);
  let sortBy = $state<FxCatalogSort>("category");

  let filtersOpen = $state(false);
  let filterAnchor = $state<HTMLButtonElement | undefined>(undefined);
  let categoriesFoldOpen = $state(true);
  let statusFoldOpen = $state(false);
  let sortFoldOpen = $state(false);

  let infoOpen = $state(false);
  let infoAnchor = $state<HTMLButtonElement | undefined>(undefined);

  let selectedId = $state<string | null>(null);
  let searchWrap = $state<HTMLElement | undefined>(undefined);
  let wasOpen = false;

  function optionalText(key: string): string | null {
    const text = t(key);
    return text === key ? null : text;
  }

  function categoryName(category: string): string {
    return optionalText(`effects.market.categories.${category}.name`) ?? category;
  }

  function categoryTagline(category: string): string | null {
    return optionalText(`effects.market.categories.${category}.tagline`);
  }

  function moduleShortTag(moduleId: string): string | null {
    return optionalText(`effects.market.short.${moduleId}`);
  }

  function moduleDetail(moduleId: string): string | null {
    return optionalText(`effects.market.details.${moduleId}`) ?? moduleDescription(moduleId);
  }

  function moduleKeywords(moduleId: string): string | null {
    return optionalText(`effects.market.keywords.${moduleId}`);
  }

  function inUse(moduleId: string): boolean {
    // Exclude active audition so temporary previewing never marks an unadded module as in-chain.
    return (
      fxChainView.isShown(moduleId) ||
      (moduleId !== fxChainView.auditionId && chain.moduleEnabled(moduleId) === true)
    );
  }

  const catalogItems = $derived<MarketCatalogItem[]>(
    chain.fxModules.map((module) => {
      const meta = fxCatalogMeta(module.id);
      return {
        id: module.id,
        module,
        visual: moduleVisual(module.id),
        category: meta.category,
        latencyMs: meta.latencyMs,
        name: moduleLabel(module.id),
        shortTag: moduleShortTag(module.id),
        summary: moduleDescription(module.id),
        categoryLabel: categoryName(meta.category),
        keywords: moduleKeywords(module.id),
        used: inUse(module.id),
        favorite: preferences.isFavoriteEffect(module.id),
      };
    }),
  );

  const filteredItems = $derived(
    filterAndSortCatalog(catalogItems, {
      query,
      categories: selectedCategories,
      onlyFavorites,
      onlyInstant,
      onlyAvailable,
      onlyInChain,
      sortBy,
    }),
  );

  const resultCount = $derived(filteredItems.length);
  const totalCount = $derived(catalogItems.length);
  const isFiltered = $derived(resultCount !== totalCount);

  function resultsText(count: number, total: number, filtered: boolean): string {
    const plural = total === 1 ? "one" : "other";
    return filtered
      ? t(`effects.market.results_filtered_${plural}`, { count, total })
      : t(`effects.market.results_all_${plural}`, { total });
  }

  const resultsLabel = $derived(resultsText(resultCount, totalCount, isFiltered));
  const resultsShort = $derived(isFiltered ? `${resultCount} / ${totalCount}` : `${totalCount}`);

  const trimmedQuery = $derived(query.trim());
  const activeCategoriesList = $derived(
    FX_CATEGORIES.filter((category) => selectedCategories.has(category)),
  );
  const statusFilterCount = $derived(
    Number(onlyFavorites) + Number(onlyInstant) + Number(onlyAvailable) + Number(onlyInChain),
  );
  const activeFilterCount = $derived(selectedCategories.size + statusFilterCount);
  const hasPopoverResettable = $derived(activeFilterCount > 0 || sortBy !== "category");
  const hasActiveChips = $derived(trimmedQuery.length > 0 || activeFilterCount > 0);

  const activeStatusChips = $derived.by<StatusChip[]>(() => {
    const chips: StatusChip[] = [];
    if (onlyFavorites) {
      chips.push({
        key: "favorites",
        label: t("effects.market.filter_favorites"),
        hue: "yellow",
        icon: "star-filled",
        clear: () => (onlyFavorites = false),
      });
    }
    if (onlyInstant) {
      chips.push({
        key: "instant",
        label: t("effects.market.filter_no_delay"),
        hue: "green",
        clear: () => (onlyInstant = false),
      });
    }
    if (onlyAvailable) {
      chips.push({
        key: "available",
        label: t("effects.market.filter_available"),
        hue: "blue",
        clear: () => (onlyAvailable = false),
      });
    }
    if (onlyInChain) {
      chips.push({
        key: "in-chain",
        label: t("effects.market.filter_in_chain"),
        hue: "accent",
        clear: () => (onlyInChain = false),
      });
    }
    return chips;
  });

  const sortOptions = $derived<RadioOption[]>([
    { value: "category", label: t("effects.market.sort_category") },
    { value: "az", label: t("effects.market.sort_az") },
    { value: "favorites", label: t("effects.market.sort_favorites") },
  ]);

  const currentSortLabel = $derived(
    sortOptions.find((option) => option.value === sortBy)?.label ?? t("effects.market.sort_category"),
  );

  const shelves = $derived.by<MarketShelf[]>(() => {
    if (filteredItems.length === 0) return [];
    if (sortBy === "category") {
      return groupCatalogByCategory(filteredItems).map((group) => ({
        key: group.category,
        title: categoryName(group.category),
        tagline: categoryTagline(group.category),
        items: group.items,
      }));
    }
    return [
      {
        key: sortBy,
        title: currentSortLabel,
        tagline: null,
        items: filteredItems,
      },
    ];
  });

  const selectedItem = $derived(
    selectedId ? filteredItems.find((item) => item.id === selectedId) ?? null : null,
  );
  const selectedDetail = $derived(selectedItem ? moduleDetail(selectedItem.id) : null);
  const selectedModified = $derived(
    selectedItem ? fxChainView.isModuleModified(selectedItem.module) : false,
  );

  function setCategory(category: FxCategory, enabled: boolean) {
    const next = new Set(selectedCategories);
    if (enabled) next.add(category);
    else next.delete(category);
    selectedCategories = next;
  }

  function clearFilters() {
    selectedCategories = new Set();
    onlyFavorites = false;
    onlyInstant = false;
    onlyAvailable = false;
    onlyInChain = false;
  }

  function resetPopoverFilters() {
    clearFilters();
    sortBy = "category";
  }

  function clearAllFilters() {
    query = "";
    clearFilters();
  }

  function resetTransientPopovers() {
    filtersOpen = false;
    infoOpen = false;
  }

  function handleClose() {
    resetTransientPopovers();
    fxChainView.stopAudition();
  }

  $effect(() => {
    if (!open) {
      wasOpen = false;
      resetTransientPopovers();
      return;
    }
    const items = filteredItems;
    if (!wasOpen) {
      wasOpen = true;
      selectedId = items[0]?.id ?? null;
      return;
    }
    const current = untrack(() => selectedId);
    if (current === null || !items.some((item) => item.id === current)) {
      selectedId = items[0]?.id ?? null;
    }
  });

  $effect(() => {
    void selectedId;
    infoOpen = false;
  });

  $effect(() => {
    const id =
      open && engine.settings.monitor_enabled && selectedItem && !selectedItem.used
        ? selectedItem.id
        : null;

    untrack(() => {
      if (id !== null) fxChainView.startAudition(id);
      else fxChainView.stopAudition();
    });
  });

  $effect(() => {
    return () => {
      fxChainView.stopAudition();
    };
  });
</script>

<Modal
  bind:open
  size="xl"
  hue="purple"
  width="92vw"
  height="min(88vh, calc(100vh - var(--titlebar-height) * 2))"
  bodyPadding="none"
  label={t("effects.market.title")}
  closeLabel={t("common.close")}
  initialFocus={() => searchWrap?.querySelector("input")}
  onclose={handleClose}
>
  {#snippet header()}
    <div class="market-heading">
      <h2 class="display market-title">{t("effects.market.title")}</h2>
      <span class="market-dot" aria-hidden="true"></span>
      <span class="market-count" aria-hidden="true">{resultsShort}</span>
      <span class="sr-only" role="status" aria-live="polite">{resultsLabel}</span>
    </div>
  {/snippet}
  <div class="market">
    <div class="toolbar">
      <div class="search-row">
        <div class="search-wrap" bind:this={searchWrap}>
          <SearchField
            bind:value={query}
            size="md"
            iconHue="purple"
            placeholder={t("effects.market.search_placeholder")}
            label={t("effects.market.search_label")}
            clearLabel={t("effects.market.search_clear")}
          />
        </div>

        <Button
          bind:ref={filterAnchor}
          size="md"
          variant="soft"
          hue="neutral"
          icon="filter"
          aria-expanded={filtersOpen}
          aria-haspopup="dialog"
          onclick={() => (filtersOpen = !filtersOpen)}
        >
          <span class="filter-btn-content">
            <span class="filter-btn-text">{t("effects.market.filters")}</span>
            {#if activeFilterCount > 0}
              <Badge hue="purple" variant="solid" size="sm">{activeFilterCount}</Badge>
            {/if}
          </span>
        </Button>
      </div>

      {#if hasActiveChips}
        <div class="active-chips">
          {#if trimmedQuery}
            <Chip
              removable
              hue="purple"
              icon="search"
              removeLabel={t("effects.market.search_clear")}
              onremove={() => (query = "")}
            >
              {trimmedQuery}
            </Chip>
          {/if}

          {#each activeCategoriesList as category (category)}
            <Chip
              removable
              hue="purple"
              removeLabel={t("effects.modules.remove", { module: categoryName(category) })}
              onremove={() => setCategory(category, false)}
            >
              {categoryName(category)}
            </Chip>
          {/each}

          {#each activeStatusChips as chip (chip.key)}
            <Chip
              removable
              hue={chip.hue}
              icon={chip.icon}
              removeLabel={t("effects.modules.remove", { module: chip.label })}
              onremove={chip.clear}
            >
              {chip.label}
            </Chip>
          {/each}

          <Button size="sm" variant="ghost" hue="neutral" onclick={clearAllFilters}>
            {t("effects.market.filters_clear_all")}
          </Button>
        </div>
      {/if}
    </div>

    <div class={["main", filteredItems.length === 0 && "empty"]}>
      {#if filteredItems.length === 0}
        <div class="empty-wrap">
          <EmptyState
            icon="search"
            hue="purple"
            title={t("effects.market.empty_title")}
            description={t("effects.market.empty_hint")}
          >
            {#snippet action()}
              <Button size="md" variant="soft" hue="purple" onclick={clearAllFilters}>
                {t("effects.market.show_all")}
              </Button>
            {/snippet}
          </EmptyState>
        </div>
      {:else}
        <div class="catalog-pane">
          {#each shelves as shelf (shelf.key)}
            <section class="shelf" aria-label={shelf.title}>
              <header class="shelf-head">
                <h3 class="eyebrow shelf-title">{shelf.title}</h3>
                {#if shelf.tagline}
                  <span class="shelf-dot" aria-hidden="true"></span>
                  <span class="shelf-tagline">{shelf.tagline}</span>
                {/if}
                <span class="shelf-rule" aria-hidden="true"></span>
                <Badge hue="neutral" variant="soft" size="sm">{shelf.items.length}</Badge>
              </header>

              <CardGrid items={shelf.items} label={shelf.title} roving currentId={selectedId}>
                {#snippet item(entry)}
                  <!-- A selection, not a toggle: the shown tile is announced with aria-current. -->
                  <CardTile
                    name={entry.name}
                    icon={entry.visual.icon}
                    hue={entry.visual.hue}
                    hint={entry.summary}
                    selected={selectedId === entry.id}
                  aria-pressed={undefined}
                    muted={entry.used}
                    favorite={entry.favorite}
                    favoriteLabel={entry.favorite
                      ? t("effects.market.favorite_remove", { name: entry.name })
                      : t("effects.market.favorite_add", { name: entry.name })}
                    onToggleFavorite={() => preferences.toggleFavoriteEffect(entry.id)}
                    onclick={() => (selectedId = entry.id)}
                  />
                {/snippet}
              </CardGrid>
            </section>
          {/each}
        </div>

        {#if selectedItem}
          <div class="inspector-pane">
            <ModulePanel
              fill
              title={selectedItem.name}
              subtitle={selectedItem.categoryLabel ?? undefined}
              icon={selectedItem.visual.icon}
              hue={selectedItem.visual.hue}
            >
              {#snippet actions()}
                {#if selectedDetail}
                  <IconButton
                    bind:ref={infoAnchor}
                    icon="info"
                    variant="solid"
                    hue="ink"
                    size="sm"
                    aria-expanded={infoOpen}
                    aria-haspopup="dialog"
                    label={t("effects.market.info_label", { name: selectedItem.name })}
                    onclick={() => (infoOpen = !infoOpen)}
                  />
                {/if}
                <IconButton
                  class="market-reset"
                  icon="refresh"
                  variant="solid"
                  hue="ink"
                  size="sm"
                  disabled={!selectedModified}
                  label={t("effects.modules.reset", { module: selectedItem.name })}
                  onclick={() => fxChainView.resetModule(selectedItem.module)}
                />
                <IconButton
                  icon={selectedItem.favorite ? "star-filled" : "star"}
                  variant="solid"
                  hue="ink"
                  size="sm"
                  pressed={selectedItem.favorite}
                  label={selectedItem.favorite
                    ? t("effects.market.favorite_remove", { name: selectedItem.name })
                    : t("effects.market.favorite_add", { name: selectedItem.name })}
                  onclick={() => preferences.toggleFavoriteEffect(selectedItem.id)}
                />
              {/snippet}

              {#if selectedItem.summary}
                <p class="summary">{selectedItem.summary}</p>
              {/if}

              <FxModuleControls module={selectedItem.module} />

              {#snippet footer()}
                {#if !selectedItem.used}
                  <Button
                    class="market-footer-cta"
                    size="md"
                    block
                    icon="plus"
                    hue={selectedItem.visual.hue}
                    onclick={() => fxChainView.add(selectedItem.module, { keepParams: true })}
                  >
                    {t("effects.market.add")}
                  </Button>
                {:else}
                  <Button
                    class="market-footer-cta"
                    size="md"
                    block
                    icon="trash"
                    hue="ink"
                    onclick={() => fxChainView.remove(selectedItem.id)}
                  >
                    {t("effects.market.remove")}
                  </Button>
                {/if}
                <IconButton
                  icon="headphones"
                  size="md"
                  variant="soft"
                  hue="blue"
                  pressed={engine.settings.monitor_enabled}
                  label={t("audio.monitor.enabled")}
                  onclick={() => void engine.setMonitorEnabled(!engine.settings.monitor_enabled)}
                />
              {/snippet}
            </ModulePanel>

            {#if selectedDetail}
              <InfoPopover
                bind:open={infoOpen}
                anchor={infoAnchor ?? null}
                label={t("effects.market.info_label", { name: selectedItem.name })}
                title={t("effects.market.info_title")}
              >
                {selectedDetail}
              </InfoPopover>
            {/if}
          </div>
        {/if}
      {/if}
    </div>
  </div>
</Modal>

<Popover
  bind:open={filtersOpen}
  anchor={filterAnchor ?? null}
  placement="bottom-end"
  arrow
  label={t("effects.market.filters_label")}
  class="market-filters-popover"
>
  <div class="filters-panel">
    <div class="filters-head">
      <span class="display-sm filters-title">{t("effects.market.filters")}</span>
      <span class="filters-reset-slot" style:visibility={hasPopoverResettable ? "visible" : "hidden"}>
        <Button
          size="sm"
          variant="ghost"
          hue="purple"
          disabled={!hasPopoverResettable}
          onclick={resetPopoverFilters}
        >
          {t("effects.market.filters_reset")}
        </Button>
      </span>
    </div>

    <div class="filters-sections">
      <Collapsible variant="card" bind:open={categoriesFoldOpen}>
        {#snippet trigger()}
          <span class="fold-trigger">
            <span class="display-sm">{t("effects.market.fold_categories")}</span>
            {#if selectedCategories.size > 0}
              <Badge hue="purple" variant="solid" size="sm">{selectedCategories.size}</Badge>
            {/if}
          </span>
        {/snippet}
        <div class="filter-options">
          {#each FX_CATEGORIES as category (category)}
            <Checkbox
              hue="purple"
              checked={selectedCategories.has(category)}
              label={categoryName(category)}
              onchange={(checked) => setCategory(category, checked)}
            />
          {/each}
        </div>
      </Collapsible>

      <Collapsible variant="card" bind:open={statusFoldOpen}>
        {#snippet trigger()}
          <span class="fold-trigger">
            <span class="display-sm">{t("effects.market.fold_status")}</span>
            {#if statusFilterCount > 0}
              <Badge hue="purple" variant="solid" size="sm">{statusFilterCount}</Badge>
            {/if}
          </span>
        {/snippet}
        <div class="filter-options">
          <Checkbox
            hue="purple"
            bind:checked={onlyFavorites}
            label={t("effects.market.filter_favorites")}
          />
          <Checkbox
            hue="purple"
            bind:checked={onlyInstant}
            label={t("effects.market.filter_no_delay")}
          />
          <Checkbox
            hue="purple"
            bind:checked={onlyAvailable}
            label={t("effects.market.filter_available")}
            onchange={(checked) => {
              if (checked) onlyInChain = false;
            }}
          />
          <Checkbox
            hue="purple"
            bind:checked={onlyInChain}
            label={t("effects.market.filter_in_chain")}
            onchange={(checked) => {
              if (checked) onlyAvailable = false;
            }}
          />
        </div>
      </Collapsible>

      <Collapsible variant="card" bind:open={sortFoldOpen}>
        {#snippet trigger()}
          <span class="fold-trigger">
            <span class="display-sm">{t("effects.market.fold_sort")}</span>
            <span class="sort-current">{currentSortLabel}</span>
          </span>
        {/snippet}
        <RadioGroup
          value={sortBy}
          options={sortOptions}
          hue="purple"
          onchange={(next) => {
            if (next === "category" || next === "az" || next === "favorites") {
              sortBy = next;
            }
          }}
        />
      </Collapsible>
    </div>
  </div>
</Popover>

<style>
  /* The modal body as a size container: the layout follows the room the catalog really has. */
  .market {
    container: market / inline-size;
    display: flex;
    flex: 1;
    flex-direction: column;
    min-height: 0;
  }

  .toolbar {
    display: grid;
    flex: none;
    gap: var(--s-2);
    padding: var(--s-3) var(--s-5);
    border-bottom: 1px solid var(--line);
    background: var(--surface);
  }

  .search-row {
    display: flex;
    align-items: center;
    gap: var(--s-3);
  }

  .search-wrap {
    flex: 1;
    min-width: 0;
  }

  .market-heading {
    display: flex;
    flex: 1;
    align-items: center;
    gap: var(--s-3);
    min-width: 0;
  }

  .market-title {
    min-width: 0;
    font-size: var(--fs-xl);
    line-height: 1;
    text-box: trim-both cap alphabetic;
  }

  .market-dot {
    flex: none;
    width: 6px;
    height: 6px;
    border-radius: var(--r-pill);
    background: currentColor;
    opacity: 0.7;
  }

  .market-count {
    flex: none;
    font-family: var(--font-display);
    font-stretch: var(--display-stretch);
    font-size: var(--fs-lg);
    letter-spacing: var(--display-tracking);
    line-height: 1;
    font-variant-numeric: tabular-nums;
    text-box: trim-both cap alphabetic;
    opacity: 0.85;
  }

  .filter-btn-content {
    display: inline-flex;
    align-items: center;
    gap: var(--s-2);
  }

  .filter-btn-text {
    line-height: 1;
    text-box: trim-both cap alphabetic;
  }

  .active-chips {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-2);
  }

  .main {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: minmax(0, 1fr) clamp(360px, 32%, 500px);
    gap: var(--s-5);
    padding: var(--s-4) var(--s-5);
  }

  .main.empty {
    grid-template-columns: minmax(0, 1fr);
    place-items: center;
    overflow-y: auto;
  }

  .empty-wrap {
    width: 100%;
    max-width: 440px;
  }

  .catalog-pane {
    display: grid;
    align-content: start;
    gap: var(--s-4);
    min-height: 0;
    overflow-y: auto;
    overscroll-behavior: contain;
    margin: -6px 0 0 -6px;
    padding: 6px var(--s-2) 0 6px;
  }

  .shelf {
    display: grid;
    gap: var(--s-3);
    min-width: 0;
  }

  .shelf-head {
    display: flex;
    align-items: center;
    gap: var(--s-2);
    min-width: 0;
  }

  .shelf-title {
    flex: none;
    line-height: 1;
    text-box: trim-both cap alphabetic;
  }

  .shelf-dot {
    flex: none;
    width: 4px;
    height: 4px;
    border-radius: var(--r-pill);
    background: var(--ink-faint);
  }

  .shelf-tagline {
    flex: 0 1 auto;
    min-width: 0;
    font-size: var(--fs-xs);
    line-height: 1.2;
    color: var(--ink-soft);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .shelf-rule {
    flex: 1;
    min-width: var(--s-3);
    height: 2px;
    border-radius: var(--r-pill);
    background: var(--line);
  }

  .inspector-pane {
    display: flex;
    flex-direction: column;
    min-height: 0;
    padding-bottom: var(--lift-2);
  }

  .summary {
    margin: 0;
    color: var(--ink-soft);
    font-size: var(--fs-sm);
    line-height: 1.4;
  }

  /* Disabled reset in the inspector: a plain dimmed icon instead of the hatched disabled fill,
     which reads as a glitch on a chip this small. */
  :global(.icon-btn.market-reset.hatched) {
    background-image: none !important;
    opacity: 0.45;
  }

  :global(.market-footer-cta) {
    flex: 1 1 0%;
    min-width: 0;
  }

  /* Portalled popover styling: keep card collapsibles on --surface over --surface-2 popover. */
  :global(div.popover.market-filters-popover) {
    width: min(320px, calc(100vw - var(--s-5)));
    padding: var(--s-3);
  }

  .filters-panel {
    --nested-fill: var(--surface);
    display: grid;
    gap: var(--s-3);
    max-height: min(540px, calc(var(--available, 80vh) - var(--s-5)));
    overflow-y: auto;
    overscroll-behavior: contain;
    padding: 2px 2px var(--lift-2);
  }

  .filters-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--s-3);
    padding-inline: var(--s-1);
  }

  .filters-title {
    line-height: 1;
    text-box: trim-both cap alphabetic;
  }

  .filters-sections {
    display: grid;
    gap: var(--s-2);
  }

  .fold-trigger {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--s-2);
    width: 100%;
    min-width: 0;
  }

  .sort-current {
    flex: none;
    font-size: var(--fs-xs);
    font-weight: 600;
    line-height: 1;
    color: var(--ink-soft);
  }

  .filter-options {
    display: grid;
    justify-items: stretch;
    gap: var(--s-1);
  }

  @container market (max-width: 959px) {
    .main {
      grid-template-columns: minmax(0, 1fr);
      grid-auto-rows: max-content;
      overflow-y: auto;
      overscroll-behavior: contain;
    }

    .catalog-pane {
      overflow-y: visible;
      margin: 0;
      padding: 0;
    }

    .inspector-pane {
      padding-bottom: var(--lift-2);
    }
  }
</style>
