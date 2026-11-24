<script lang="ts" module>
  export interface CardGridItem {
    id: string;
    /** Items of one group stay side by side; a drag can only move an item inside its own group. */
    group?: string;
  }
</script>

<script lang="ts" generics="T extends CardGridItem">
  // The grid every collection of compact cards sits in: one minimum column width and one gap for all.
  // With `sortable`, a card can be dragged to another place of the (wrapping) grid:
  //   - a press only becomes a drag after it travels a few pixels, so a plain click still reaches the
  //     card; a drag never ends in a click;
  //   - the card follows the pointer, the others slide aside to their new slots, a block marks the slot
  //     the card will take, and the drop settles with a FLIP animation;
  //   - Escape (or losing the window's focus) puts everything back.
  // Controls of a card that must not start a drag carry `data-no-drag`. The keyboard way to move a
  // card is the caller's (a context-menu entry or a shortcut); `onreorder` gets the whole new order.
  // With `roving`, the grid is one tab stop: arrow keys (and Home/End) move between the cards'
  // main buttons, and Tab from there still reaches that card's own on-card buttons.
  import { onDestroy, tick, type Snippet } from "svelte";
  import { playFlip, snapshotRects } from "../audio/flip";
  import { staggerIn } from "../motion";

  interface Props {
    items: T[];
    /** Renders one card. */
    item: Snippet<[T, { index: number; dragging: boolean }]>;
    /** A last cell, after the cards (the "add" tile). */
    tail?: Snippet;
    label?: string;
    sortable?: boolean;
    /** The new order of every id, fired once per drop that changed it. */
    onreorder?: (order: string[]) => void;
    /** Sentence for screen readers after a drop. */
    dropMessage?: (id: string, position: number, total: number) => string;
    /** One tab stop for the whole grid, arrow keys between cards. */
    roving?: boolean;
    /** With `roving`: the card that holds the tab stop until focus moves (e.g. the selected one). */
    currentId?: string | null;
  }

  let {
    items,
    item,
    tail,
    label,
    sortable = false,
    onreorder,
    dropMessage,
    roving = false,
    currentId = null,
  }: Props = $props();

  const DRAG_THRESHOLD_PX = 5;
  const LIFT_SCALE = 1.03;
  const STAGGER_STEP_MS = 20;
  const NO_DRAG_SELECTOR = "[data-no-drag]";
  /** A card's main control: the first button of its cell. */
  const MAIN_SELECTOR = "button";

  // The local order follows `items` but survives until the caller catches up after a drop.
  let order = $derived(items.map((entry) => entry.id));
  const byId = $derived(new Map(items.map((entry) => [entry.id, entry])));
  const ordered = $derived(order.flatMap((id) => byId.get(id) ?? []));

  const elements = new Map<string, HTMLElement>();
  let container: HTMLUListElement | undefined = $state();
  let dragId = $state<string | null>(null);
  let indicator = $state<{ left: number; top: number; width: number; height: number } | null>(null);
  let liveMessage = $state("");

  let press: { id: string; pointerId: number; x: number; y: number } | null = null;
  let slots: DOMRect[] = [];
  let dragIndex = 0;
  let targetIndex = 0;
  let minIndex = 0;
  let maxIndex = 0;
  let deltaX = 0;
  let deltaY = 0;

  function register(node: HTMLElement, id: string) {
    elements.set(id, node);
    return {
      destroy() {
        if (elements.get(id) === node) elements.delete(id);
      },
    };
  }

  function watchWindow() {
    window.addEventListener("pointermove", onWindowMove);
    window.addEventListener("pointerup", onWindowUp);
    window.addEventListener("pointercancel", onWindowCancel);
    window.addEventListener("keydown", onWindowKeyDown, true);
    window.addEventListener("blur", onWindowCancel);
  }

  function unwatchWindow() {
    window.removeEventListener("pointermove", onWindowMove);
    window.removeEventListener("pointerup", onWindowUp);
    window.removeEventListener("pointercancel", onWindowCancel);
    window.removeEventListener("keydown", onWindowKeyDown, true);
    window.removeEventListener("blur", onWindowCancel);
  }

  function onPointerDown(event: PointerEvent, entry: T) {
    if (!sortable || event.button !== 0 || press !== null || dragId !== null) return;
    if (event.target instanceof Element && event.target.closest(NO_DRAG_SELECTOR)) return;
    press = { id: entry.id, pointerId: event.pointerId, x: event.clientX, y: event.clientY };
    watchWindow();
  }

  function onWindowMove(event: PointerEvent) {
    if (!press || event.pointerId !== press.pointerId) return;
    deltaX = event.clientX - press.x;
    deltaY = event.clientY - press.y;
    if (dragId === null) {
      if (Math.hypot(deltaX, deltaY) < DRAG_THRESHOLD_PX) return;
      startDrag(press.id);
    }
    retarget();
    applyLayout();
  }

  function onWindowUp(event: PointerEvent) {
    if (!press || event.pointerId !== press.pointerId) return;
    if (dragId === null) {
      press = null;
      unwatchWindow();
      return;
    }
    void finishDrag(false);
  }

  function onWindowCancel() {
    if (dragId === null) {
      press = null;
      unwatchWindow();
      return;
    }
    void finishDrag(true);
  }

  function onWindowKeyDown(event: KeyboardEvent) {
    if (event.key !== "Escape" || dragId === null) return;
    event.preventDefault();
    event.stopPropagation();
    void finishDrag(true);
  }

  function startDrag(id: string) {
    slots = order.map((entryId) => elements.get(entryId)!.getBoundingClientRect());
    dragIndex = order.indexOf(id);
    targetIndex = dragIndex;
    const group = byId.get(id)?.group;
    minIndex = order.findIndex((entryId) => byId.get(entryId)?.group === group);
    maxIndex = order.length - 1;
    while (maxIndex > minIndex && byId.get(order[maxIndex])?.group !== group) maxIndex--;
    dragId = id;
    window.getSelection()?.removeAllRanges();
  }

  /** The slot, inside the dragged item's group, whose centre is nearest to the dragged card's centre. */
  function retarget() {
    const origin = slots[dragIndex];
    const x = origin.left + origin.width / 2 + deltaX;
    const y = origin.top + origin.height / 2 + deltaY;
    let best = dragIndex;
    let bestDistance = Infinity;
    for (let index = minIndex; index <= maxIndex; index++) {
      const slot = slots[index];
      const distance = Math.hypot(slot.left + slot.width / 2 - x, slot.top + slot.height / 2 - y);
      if (distance < bestDistance) {
        bestDistance = distance;
        best = index;
      }
    }
    targetIndex = best;
  }

  /** Order of ids with the dragged item moved to `target`. */
  function orderWithTarget(target: number): string[] {
    const next = order.filter((_, index) => index !== dragIndex);
    next.splice(target, 0, order[dragIndex]);
    return next;
  }

  function applyLayout() {
    if (dragId === null || !container) return;
    const next = orderWithTarget(targetIndex);
    next.forEach((id, position) => {
      const element = elements.get(id)!;
      const from = slots[order.indexOf(id)];
      const to = slots[position];
      if (id === dragId) {
        // The card keeps following the pointer from its own start slot, whatever the others do.
        element.style.transform = `translate(${deltaX}px, ${deltaY}px) scale(${LIFT_SCALE})`;
        return;
      }
      const dx = to.left - from.left;
      const dy = to.top - from.top;
      element.style.transform = dx === 0 && dy === 0 ? "" : `translate(${dx}px, ${dy}px)`;
    });
    const origin = container.getBoundingClientRect();
    const slot = slots[targetIndex];
    indicator = { left: slot.left - origin.left, top: slot.top - origin.top, width: slot.width, height: slot.height };
  }

  /** The click that follows a drag's release must not press the card under the pointer. */
  function swallowNextClick() {
    const swallow = (event: MouseEvent) => {
      event.stopPropagation();
      event.preventDefault();
    };
    window.addEventListener("click", swallow, { capture: true, once: true });
    setTimeout(() => window.removeEventListener("click", swallow, true), 0);
  }

  async function finishDrag(cancelled: boolean) {
    const id = dragId;
    if (id === null) return;
    unwatchWindow();
    swallowNextClick();
    const before = snapshotRects(elements);
    const nextOrder = cancelled ? order : orderWithTarget(targetIndex);
    const changed = nextOrder.some((entryId, index) => entryId !== order[index]);
    dragId = null;
    indicator = null;
    press = null;
    for (const element of elements.values()) {
      element.style.transition = "none";
      element.style.transform = "";
    }
    order = nextOrder;
    if (!cancelled && changed) {
      liveMessage = dropMessage?.(id, nextOrder.indexOf(id) + 1, nextOrder.length) ?? "";
      onreorder?.([...nextOrder]);
    }
    await tick();
    for (const element of elements.values()) element.style.transition = "";
    playFlip(elements, before);
  }

  // ---- Roving focus ----
  let focusedId = $state<string | null>(null);
  const rovingId = $derived.by(() => {
    if (focusedId !== null && byId.has(focusedId)) return focusedId;
    if (currentId !== null && byId.has(currentId)) return currentId;
    return order[0] ?? null;
  });

  // Only the roving card's buttons are tabbable; the rest stay reachable with the arrow keys.
  $effect(() => {
    if (!roving) return;
    const keep = rovingId;
    void ordered;
    // After the cells (and their `register` actions) of this update are in place.
    void tick().then(() => {
      for (const [id, element] of elements) {
        for (const button of element.querySelectorAll("button")) {
          if (id === keep) button.removeAttribute("tabindex");
          else button.setAttribute("tabindex", "-1");
        }
      }
    });
  });

  function cellIdOf(node: EventTarget | null): string | null {
    if (!(node instanceof Element)) return null;
    for (const [id, element] of elements) if (element.contains(node)) return id;
    return null;
  }

  function onFocusIn(event: FocusEvent) {
    if (!roving) return;
    const id = cellIdOf(event.target);
    if (id !== null) focusedId = id;
  }

  /** Cards per row, read from the layout (cards of one row share their top edge). */
  function columnCount(): number {
    const tops = order.map((id) => elements.get(id)?.offsetTop ?? 0);
    const count = tops.findIndex((top) => top !== tops[0]);
    return count <= 0 ? Math.max(tops.length, 1) : count;
  }

  function onKeyDown(event: KeyboardEvent) {
    if (!roving || dragId !== null || event.altKey || event.ctrlKey || event.metaKey) return;
    const id = cellIdOf(event.target);
    if (id === null) return;
    const from = order.indexOf(id);
    const last = order.length - 1;
    const columns = columnCount();
    let to: number;
    switch (event.key) {
      case "ArrowRight":
        to = Math.min(from + 1, last);
        break;
      case "ArrowLeft":
        to = Math.max(from - 1, 0);
        break;
      case "ArrowDown":
        to = from + columns <= last ? from + columns : from;
        break;
      case "ArrowUp":
        to = from - columns >= 0 ? from - columns : from;
        break;
      case "Home":
        to = 0;
        break;
      case "End":
        to = last;
        break;
      default:
        return;
    }
    event.preventDefault();
    const target = order[to];
    focusedId = target;
    elements.get(target)?.querySelector<HTMLElement>(MAIN_SELECTOR)?.focus();
  }

  onDestroy(unwatchWindow);
</script>

<!-- Focus and arrow keys bubble up from the cards' buttons; the list itself is never focused. -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<ul
  bind:this={container}
  class={["card-grid", sortable && "sortable", dragId !== null && "dragging"]}
  role="list"
  aria-label={label}
  onfocusin={onFocusIn}
  onkeydown={onKeyDown}
>
  {#if indicator}
    <li
      class="drop"
      aria-hidden="true"
      style:left="{indicator.left}px"
      style:top="{indicator.top}px"
      style:width="{indicator.width}px"
      style:height="{indicator.height}px"
    ></li>
  {/if}
  {#each ordered as entry, index (entry.id)}
    <li
      class={["cell", dragId === entry.id && "lifted"]}
      use:register={entry.id}
      use:staggerIn={{ index, step: STAGGER_STEP_MS }}
      onpointerdown={(event) => onPointerDown(event, entry)}
    >
      {@render item(entry, { index, dragging: dragId === entry.id })}
    </li>
  {/each}
  {#if tail}
    <li class="cell" use:staggerIn={{ index: ordered.length, step: STAGGER_STEP_MS }}>
      {@render tail()}
    </li>
  {/if}
</ul>
<p class="sr-only" role="status" aria-live="polite">{liveMessage}</p>

<style>
  .card-grid {
    position: relative;
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(var(--card-col), 1fr));
    gap: var(--s-3);
    margin: 0;
    padding: 0 0 var(--lift-3);
    list-style: none;
  }

  .cell {
    position: relative;
    z-index: 1;
    min-width: 0;
    transition: transform var(--dur-3) var(--ease-out);
  }

  .dragging {
    user-select: none;
    -webkit-user-select: none;
    cursor: grabbing;
  }

  .dragging :global(button) {
    cursor: grabbing;
  }

  .cell.lifted {
    z-index: 3;
    transition: none;
    filter: drop-shadow(0 var(--lift-3) 0 var(--shadow-color));
  }

  .drop {
    position: absolute;
    z-index: 0;
    border-radius: var(--r-lg);
    background: var(--accent-soft);
    pointer-events: none;
    transition:
      left var(--dur-3) var(--ease-out),
      top var(--dur-3) var(--ease-out);
  }
</style>
