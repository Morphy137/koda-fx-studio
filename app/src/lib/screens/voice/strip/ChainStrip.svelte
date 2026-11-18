<script lang="ts">
  // The signal path, left to right: the fixed input, the modules in use and the fixed output, in a
  // horizontally scrolling strip. Drag a tile (or pick it up with Space and move it
  // with the arrows) to reorder; click or focus one to edit it; right-click for its menu; Delete
  // removes it.
  import { chain, engine, moduleLabel } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Menu, ScrollArea, motionReduced, type Point } from "$lib/ui";
  import { SortableStrip, type SortableAnnouncement, type SortableItem } from "$lib/ui/audio";
  import { isFixedModule, isRemovableModule } from "../modules";
  import { removeModule, reorderVisible } from "../module-actions";
  import { selection } from "../selection.svelte";
  import ChainTile from "./ChainTile.svelte";
  import { visibleStrip } from "../visible-modules.svelte";
  import { tileMenuItems } from "./tile-menu";

  /** Space between tiles, which holds the arrow (also read by the tiles). */
  const STRIP_GAP = "var(--s-5)";
  const TILE_SELECTOR = "[data-module]";
  const ITEM_SELECTOR = "[role='listitem']";

  let viewport: HTMLDivElement | undefined = $state();
  let announcement = $state("");
  let menuModule = $state<string | null>(null);
  let menuPoint = $state<Point | null>(null);
  let menuOpen = $state(false);

  const hintId = $props.id();
  const items = $derived<SortableItem[]>(
    visibleStrip().map((id) => ({ id, fixed: isFixedModule(id) })),
  );
  const selected = $derived(selection.moduleId);
  const flowing = $derived(engine.isRunning);

  function linkFor(index: number): "none" | "idle" | "flowing" {
    if (index >= items.length - 1) return "none";
    const bothOn = chain.moduleEnabled(items[index].id) !== false && chain.moduleEnabled(items[index + 1].id) !== false;
    return flowing && bothOn ? "flowing" : "idle";
  }

  function itemLabel(item: SortableItem): string {
    const module = moduleLabel(item.id);
    const state = chain.moduleEnabled(item.id) === false ? t("voice.state.off") : t("voice.state.on");
    const position = items.findIndex((entry) => entry.id === item.id) + 1;
    return t("voice.strip.item", { module, state, position, total: items.length });
  }

  function announce(message: SortableAnnouncement) {
    announcement = t(`voice.announce.${message.type}`, {
      module: moduleLabel(message.id),
      position: message.position,
      total: message.total,
    });
  }

  function reorder(order: string[]) {
    reorderVisible(order.filter((id) => !isFixedModule(id)));
  }

  /** The module of the tile inside (or around) an event target. */
  function moduleAt(target: EventTarget | null): string | null {
    if (!(target instanceof Element)) return null;
    const tile = target.closest(TILE_SELECTOR) ?? target.closest(ITEM_SELECTOR)?.querySelector(TILE_SELECTOR);
    return tile?.getAttribute("data-module") ?? null;
  }

  function selectAt(event: Event) {
    const moduleId = moduleAt(event.target);
    if (moduleId) selection.select(moduleId);
  }

  function openMenu(moduleId: string, point: Point) {
    menuModule = moduleId;
    menuPoint = point;
    menuOpen = true;
  }

  function onContextMenu(event: MouseEvent) {
    const moduleId = moduleAt(event.target);
    if (!moduleId) return;
    event.preventDefault();
    selection.select(moduleId);
    openMenu(moduleId, { x: event.clientX, y: event.clientY });
  }

  function onKeyDown(event: KeyboardEvent) {
    const isMenuKey = event.key === "ContextMenu" || (event.key === "F10" && event.shiftKey);
    const moduleId = moduleAt(event.target);
    if (event.key === "Delete" && moduleId && isRemovableModule(moduleId) && event.target instanceof HTMLElement) {
      event.preventDefault();
      removeModule(moduleId);
      return;
    }
    if (!isMenuKey || !moduleId || !(event.target instanceof HTMLElement)) return;
    event.preventDefault();
    const rect = event.target.getBoundingClientRect();
    openMenu(moduleId, { x: rect.left + rect.width / 2, y: rect.bottom });
  }

  // Keep the selected tile in view when the selection comes from elsewhere (a link, a hash).
  $effect(() => {
    const moduleId = selected;
    if (!viewport) return;
    const tile = viewport.querySelector<HTMLElement>(`[data-module="${moduleId}"]`);
    if (!tile) return;
    const area = viewport.getBoundingClientRect();
    const box = tile.getBoundingClientRect();
    if (box.left >= area.left && box.right <= area.right) return;
    const offset = box.left + box.width / 2 - (area.left + area.width / 2);
    viewport.scrollBy({ left: offset, behavior: motionReduced() ? "auto" : "smooth" });
  });
</script>

<div class="strip" style="--strip-gap: {STRIP_GAP}">
  <p id={hintId} class="sr-only">{t("voice.strip.hint")}</p>
  <ScrollArea orientation="horizontal" label={t("voice.strip.label")} bind:viewport>
    <div class="track">
      <SortableStrip
        {items}
        gap="var(--strip-gap)"
        ariaLabel={t("voice.strip.label")}
        {itemLabel}
        {announce}
        onreorder={reorder}
        onclick={selectAt}
        onfocusin={selectAt}
        oncontextmenu={onContextMenu}
        onkeydown={onKeyDown}
        aria-describedby={hintId}
      >
        {#snippet item(entry: SortableItem, state: { index: number; dragging: boolean })}
          <ChainTile
            moduleId={entry.id}
            selected={entry.id === selected}
            fixed={entry.fixed === true}
            link={linkFor(state.index)}
          />
        {/snippet}
      </SortableStrip>
    </div>
  </ScrollArea>
  <p class="sr-only" role="status" aria-live="polite">{announcement}</p>
</div>

{#if menuModule}
  <Menu bind:open={menuOpen} anchor={menuPoint} items={tileMenuItems(menuModule)} label={moduleLabel(menuModule)} />
{/if}

<style>
  .strip {
    min-width: 0;
  }

  /* Room for the raised selected tile, its hard shadow and the notch below it. */
  .track {
    width: max-content;
    padding: var(--s-3) var(--s-2) var(--s-5);
  }
</style>
