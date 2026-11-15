<script lang="ts">
  // Dependency-free drag-to-reorder list (horizontal or vertical) built on pointer events.
  //
  // Pointer: press and drag an item; it lifts, neighbours slide out of the way, a drop indicator marks the
  //          slot, and on release the list is reordered with a FLIP animation.
  // Keyboard: focus an item, Space picks it up, arrows move it, Space / Enter drops, Escape cancels.
  // Handle mode: only elements marked `data-sortable-handle` inside an item start a drag (and, for the
  //          keyboard, receive the keys). Without it, presses on interactive children (buttons, inputs,
  //          sliders) are left alone; add `data-no-drag` to exclude other regions.
  import { tick, type Snippet } from "svelte";
  import type { HTMLAttributes } from "svelte/elements";
  import { pointerDrag, type PointerDragOptions } from "./actions";
  import { playFlip, snapshotRects } from "./flip";
  import type { SortableAnnouncement, SortableItem } from "./types";

  interface Props extends Omit<HTMLAttributes<HTMLDivElement>, "children"> {
    items: SortableItem[];
    /** Renders one item. `index` is its current position; `dragging` is true while it is lifted. */
    item: Snippet<[SortableItem, { index: number; dragging: boolean }]>;
    orientation?: "horizontal" | "vertical";
    handle?: boolean;
    /** Space between items as a CSS length. */
    gap?: string;
    ariaLabel?: string;
    /** Accessible name of each item (supplied by the caller). */
    itemLabel?: (item: SortableItem) => string;
    /** Receives structured events for screen-reader text; the caller turns them into localised sentences. */
    announce?: (message: SortableAnnouncement) => void;
    /** The new id order, fired once per drop that changed it. */
    onreorder?: (order: string[]) => void;
  }

  let {
    items,
    item,
    orientation = "horizontal",
    handle = false,
    gap = "var(--s-3)",
    ariaLabel,
    itemLabel,
    announce,
    onreorder,
    class: className,
    style,
    ...rest
  }: Props = $props();

  const LIFT_SCALE = 1.03;
  const INTERACTIVE_SELECTOR = "button, input, select, textarea, a, [role='slider'], [role='button'], [contenteditable], [data-no-drag]";
  const HANDLE_SELECTOR = "[data-sortable-handle]";

  interface Slot {
    start: number;
    size: number;
  }

  // The local order follows `items` but survives until the caller catches up after a drop.
  let order = $derived(items.map((entry) => entry.id));
  const byId = $derived(new Map(items.map((entry) => [entry.id, entry])));
  const ordered = $derived(order.flatMap((id) => byId.get(id) ?? []));
  const vertical = $derived(orientation === "vertical");

  const elements = new Map<string, HTMLElement>();
  let container: HTMLDivElement | undefined = $state();

  let dragId = $state<string | null>(null);
  let mode = $state<"pointer" | "keyboard">("pointer");
  let indicator = $state<{ left: number; top: number; width: number; height: number } | null>(null);

  let slots: Slot[] = [];
  let crossStart = 0;
  let crossSize = 0;
  let dragIndex = 0;
  let targetIndex = 0;
  let pointerDelta = 0;
  let minIndex = 0;
  let maxIndex = 0;

  function register(node: HTMLElement, id: string) {
    elements.set(id, node);
    return {
      destroy() {
        if (elements.get(id) === node) elements.delete(id);
      },
    };
  }

  function axisStart(rect: DOMRect): number {
    return vertical ? rect.top : rect.left;
  }
  function axisSize(rect: DOMRect): number {
    return vertical ? rect.height : rect.width;
  }

  function measure(id: string) {
    slots = order.map((entryId) => {
      const rect = elements.get(entryId)!.getBoundingClientRect();
      return { start: axisStart(rect), size: axisSize(rect) };
    });
    const dragged = elements.get(id)!.getBoundingClientRect();
    crossStart = vertical ? dragged.left : dragged.top;
    crossSize = vertical ? dragged.width : dragged.height;
    dragIndex = order.indexOf(id);
    targetIndex = dragIndex;
    pointerDelta = 0;
    minIndex = 0;
    while (minIndex < items.length && byId.get(order[minIndex])?.fixed) minIndex++;
    maxIndex = order.length - 1;
    while (maxIndex >= 0 && byId.get(order[maxIndex])?.fixed) maxIndex--;
  }

  /** Order of ids with the dragged item moved to `target`. */
  function orderWithTarget(target: number): string[] {
    const next = order.filter((_, index) => index !== dragIndex);
    next.splice(target, 0, order[dragIndex]);
    return next;
  }

  function applyLayout() {
    if (dragId === null || slots.length === 0) return;
    const gapPx = slots.length > 1 ? slots[1].start - (slots[0].start + slots[0].size) : 0;
    const next = orderWithTarget(targetIndex);
    let cursor = slots[0].start;
    let draggedStart = cursor;
    for (const id of next) {
      const original = slots[order.indexOf(id)];
      const element = elements.get(id)!;
      if (id === dragId) {
        draggedStart = cursor;
        const offset = mode === "pointer" ? pointerDelta : cursor - original.start;
        element.style.transform = `${vertical ? "translateY" : "translateX"}(${offset}px) scale(${LIFT_SCALE})`;
      } else {
        const offset = cursor - original.start;
        element.style.transform = offset === 0 ? "" : `${vertical ? "translateY" : "translateX"}(${offset}px)`;
      }
      cursor += original.size + gapPx;
    }
    const origin = container!.getBoundingClientRect();
    const size = slots[dragIndex].size;
    indicator = vertical
      ? { left: crossStart - origin.left, top: draggedStart - origin.top, width: crossSize, height: size }
      : { left: draggedStart - origin.left, top: crossStart - origin.top, width: size, height: crossSize };
  }

  function startDrag(id: string, nextMode: "pointer" | "keyboard") {
    mode = nextMode;
    measure(id);
    dragId = id;
    announce?.({ type: "pickup", id, position: dragIndex + 1, total: order.length });
    applyLayout();
  }

  function retarget(draggedCenter: number) {
    let target = 0;
    for (let index = 0; index < slots.length; index++) {
      if (index === dragIndex) continue;
      if (slots[index].start + slots[index].size / 2 < draggedCenter) target++;
    }
    const clamped = Math.min(Math.max(target, minIndex), maxIndex);
    if (clamped !== targetIndex) {
      targetIndex = clamped;
      announce?.({ type: "move", id: dragId!, position: targetIndex + 1, total: order.length });
    }
  }

  async function finishDrag(cancelled: boolean, refocus: boolean) {
    const id = dragId;
    if (id === null) return;
    const before = snapshotRects(elements);
    const nextOrder = cancelled ? order : orderWithTarget(targetIndex);
    const changed = nextOrder.some((entryId, index) => entryId !== order[index]);
    dragId = null;
    indicator = null;
    for (const element of elements.values()) {
      element.style.transition = "none";
      element.style.transform = "";
    }
    order = nextOrder;
    announce?.({
      type: cancelled ? "cancel" : "drop",
      id,
      position: (cancelled ? dragIndex : targetIndex) + 1,
      total: nextOrder.length,
    });
    if (changed) onreorder?.([...nextOrder]);
    await tick();
    for (const element of elements.values()) element.style.transition = "";
    playFlip(elements, before);
    if (refocus) elements.get(id)?.focus({ preventScroll: true });
  }

  function dragOptions(entry: SortableItem): PointerDragOptions {
    return {
      ondown(event) {
        if (entry.fixed) return false;
        const target = event.target as Element | null;
        if (handle) {
          if (!target?.closest(HANDLE_SELECTOR)) return false;
        } else if (target?.closest(INTERACTIVE_SELECTOR) && target.closest(INTERACTIVE_SELECTOR) !== event.currentTarget) {
          return false;
        }
        return true;
      },
      onmove(move) {
        if (dragId !== null && mode === "keyboard") return;
        if (dragId === null) startDrag(entry.id, "pointer");
        pointerDelta = vertical ? move.totalY : move.totalX;
        const slot = slots[dragIndex];
        retarget(slot.start + slot.size / 2 + pointerDelta);
        applyLayout();
      },
      onend(end) {
        if (dragId === entry.id && mode === "pointer") void finishDrag(end.cancelled, false);
      },
    };
  }

  function onKeyDown(event: KeyboardEvent, entry: SortableItem) {
    if (entry.fixed) return;
    const target = event.target as Element | null;
    const wrapper = event.currentTarget as Element;
    const fromControl = handle ? target?.closest(HANDLE_SELECTOR) : target === wrapper;
    if (!fromControl) return;

    if (dragId === null) {
      if (event.key === " " || event.key === "Enter") {
        event.preventDefault();
        startDrag(entry.id, "keyboard");
      }
      return;
    }
    if (dragId !== entry.id || mode !== "keyboard") return;

    const backward = vertical ? "ArrowUp" : "ArrowLeft";
    const forward = vertical ? "ArrowDown" : "ArrowRight";
    if (event.key === backward || event.key === forward) {
      event.preventDefault();
      const next = Math.min(Math.max(targetIndex + (event.key === forward ? 1 : -1), minIndex), maxIndex);
      if (next !== targetIndex) {
        targetIndex = next;
        announce?.({ type: "move", id: entry.id, position: next + 1, total: order.length });
        applyLayout();
      }
    } else if (event.key === " " || event.key === "Enter") {
      event.preventDefault();
      void finishDrag(false, true);
    } else if (event.key === "Escape") {
      event.preventDefault();
      void finishDrag(true, true);
    }
  }

  function onItemBlur(entry: SortableItem) {
    if (dragId === entry.id && mode === "keyboard") void finishDrag(true, false);
  }
</script>

<div
  class={["sortable", orientation, className]}
  class:dragging={dragId !== null}
  style="--gap:{gap}{style ? `;${style}` : ''}"
  role="list"
  aria-label={ariaLabel}
  bind:this={container}
  {...rest}
>
  {#if indicator}
    <div
      class="drop"
      style:left="{indicator.left}px"
      style:top="{indicator.top}px"
      style:width="{indicator.width}px"
      style:height="{indicator.height}px"
    ></div>
  {/if}
  {#each ordered as entry, index (entry.id)}
    <!-- The item is a focusable container so the keyboard can pick it up; its own controls stay separately focusable. -->
    <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
    <div
      class="item"
      class:lifted={dragId === entry.id}
      class:picked={dragId === entry.id && mode === "keyboard"}
      class:fixed={entry.fixed}
      class:handled={handle}
      role="listitem"
      aria-label={itemLabel?.(entry)}
      tabindex={handle || entry.fixed ? undefined : 0}
      use:register={entry.id}
      use:pointerDrag={dragOptions(entry)}
      onkeydown={(event) => onKeyDown(event, entry)}
      onfocusout={() => onItemBlur(entry)}
    >
      {@render item(entry, { index, dragging: dragId === entry.id })}
    </div>
  {/each}
</div>

<style>
  .sortable {
    position: relative;
    display: flex;
    gap: var(--gap);
  }
  .horizontal {
    flex-direction: row;
    align-items: stretch;
  }
  .vertical {
    flex-direction: column;
  }
  .dragging {
    user-select: none;
    -webkit-user-select: none;
  }

  .item {
    position: relative;
    z-index: 1;
    border-radius: var(--r-md);
    transition: transform var(--dur-3) var(--ease-out);
    outline: none;
    touch-action: none;
  }
  .item:not(.fixed):not(.handled) {
    cursor: grab;
  }
  .item:focus-visible {
    box-shadow: var(--focus-ring);
  }
  :global(.sortable [data-sortable-handle]) {
    cursor: grab;
    touch-action: none;
  }

  .item.lifted {
    z-index: 3;
    cursor: grabbing;
    filter: drop-shadow(0 var(--lift-3) 0 var(--shadow-color));
  }
  .item.lifted:not(.picked) {
    transition: none;
  }
  .item.picked {
    box-shadow: var(--focus-ring);
  }

  .drop {
    position: absolute;
    z-index: 0;
    border-radius: var(--r-md);
    background: var(--accent-soft);
    pointer-events: none;
    transition:
      left var(--dur-3) var(--ease-out),
      top var(--dur-3) var(--ease-out);
  }
</style>
