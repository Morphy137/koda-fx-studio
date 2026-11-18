<script lang="ts">
  // One floating menu level. Used by Menu / ContextMenu and recursively for submenus.
  import { tick } from "svelte";
  import Icon from "../icons/Icon.svelte";
  import { floating, type Anchor } from "../layer/floating";
  import { layer, portal, type DismissReason } from "../layer/layers";
  import type { Placement } from "../layer/position";
  import { popIn } from "../motion";
  import MenuPanel from "./MenuPanel.svelte";
  import { isEntry, type MenuEntry, type MenuItem } from "./menu-types";

  type CloseReason = DismissReason | "select" | "tab" | "arrow";

  interface Props {
    items: MenuItem[];
    anchor: Anchor;
    placement?: Placement;
    alignOffset?: number;
    /** Focus the first item on open (keyboard use); otherwise the panel itself. */
    focusFirst?: boolean;
    label?: string;
    /** "self" closes just this level, "all" closes the whole tree. */
    /** Submenus open to the side of their parent row and close with ArrowLeft. */
    nested?: boolean;
    onclose: (scope: "self" | "all", reason: CloseReason) => void;
  }

  const OFFSET_PX = 6;
  const SUBMENU_OFFSET_PX = -2;
  const SUBMENU_ALIGN_PX = -8;
  const SUBMENU_HOVER_DELAY_MS = 140;
  const TYPEAHEAD_RESET_MS = 700;
  const ICON_SIZE = 18;

  let {
    items,
    anchor,
    placement = "bottom-start",
    alignOffset = 0,
    focusFirst = false,
    label,
    nested = false,
    onclose,
  }: Props = $props();

  const id = $props.id();
  let panel: HTMLDivElement | undefined = $state();
  let openSubmenu = $state<{ index: number; byKeyboard: boolean } | null>(null);
  let typed = "";
  let typedTimer: ReturnType<typeof setTimeout> | undefined;
  let hoverTimer: ReturnType<typeof setTimeout> | undefined;

  const entryIndexes = $derived(items.flatMap((item, index) => (isEntry(item) ? [index] : [])));
  const hasLeading = $derived(
    items.some((item) => isEntry(item) && (item.icon || item.kind === "checkbox" || item.kind === "radio")),
  );
  const anchorElement = $derived(anchor instanceof HTMLElement ? anchor : null);

  function elementFor(index: number): HTMLElement | null {
    return panel?.querySelector<HTMLElement>(`[data-index="${index}"]`) ?? null;
  }

  function focusEntry(position: number) {
    const index = entryIndexes[position];
    if (index !== undefined) elementFor(index)?.focus({ preventScroll: false });
  }

  function currentPosition(): number {
    const focused = panel?.querySelector<HTMLElement>("[data-index]:focus");
    return focused ? entryIndexes.indexOf(Number(focused.dataset.index)) : -1;
  }

  function enabledPosition(from: number, step: 1 | -1): number {
    const count = entryIndexes.length;
    for (let offset = 1; offset <= count; offset++) {
      const position = (from + step * offset + count * offset) % count;
      const entry = items[entryIndexes[position]] as MenuEntry;
      if (!entry.disabled) return position;
    }
    return -1;
  }

  function dismiss(reason: DismissReason) {
    onclose("self", reason);
  }

  function activate(index: number, byKeyboard: boolean) {
    const item = items[index];
    if (!isEntry(item) || item.disabled) return;
    if (item.kind === "submenu") {
      openSubmenu = { index, byKeyboard };
      return;
    }
    if (item.kind === "checkbox") item.onselect?.(!item.checked);
    else item.onselect?.();
    if (!item.keepOpen) onclose("all", "select");
  }

  function closeSubmenu(restoreFocus: boolean) {
    const index = openSubmenu?.index;
    openSubmenu = null;
    if (restoreFocus && index !== undefined) void tick().then(() => elementFor(index)?.focus());
  }

  function onSubmenuClose(scope: "self" | "all", reason: CloseReason) {
    if (scope === "all") onclose("all", reason);
    else closeSubmenu(reason === "escape" || reason === "arrow");
  }

  function typeahead(char: string) {
    clearTimeout(typedTimer);
    typed += char.toLowerCase();
    typedTimer = setTimeout(() => (typed = ""), TYPEAHEAD_RESET_MS);
    const from = currentPosition();
    const count = entryIndexes.length;
    for (let offset = typed.length === 1 ? 1 : 0; offset <= count; offset++) {
      const position = (from + offset + count) % count;
      const entry = items[entryIndexes[position]] as MenuEntry;
      if (!entry.disabled && entry.label.toLowerCase().startsWith(typed)) {
        focusEntry(position);
        return;
      }
    }
  }

  function onkeydown(event: KeyboardEvent) {
    const position = currentPosition();
    switch (event.key) {
      case "ArrowDown":
        focusEntry(enabledPosition(position, 1));
        break;
      case "ArrowUp":
        focusEntry(enabledPosition(position < 0 ? 0 : position, -1));
        break;
      case "Home":
        focusEntry(enabledPosition(-1, 1));
        break;
      case "End":
        focusEntry(enabledPosition(entryIndexes.length, -1));
        break;
      case "ArrowRight": {
        const item = position >= 0 ? items[entryIndexes[position]] : null;
        if (item?.kind !== "submenu") return;
        activate(entryIndexes[position], true);
        break;
      }
      case "ArrowLeft":
        if (!nested) return;
        onclose("self", "arrow");
        break;
      case "Tab":
        onclose("all", "tab");
        break;
      case "Enter":
      case " ":
        if (position < 0) return;
        activate(entryIndexes[position], true);
        break;
      default:
        if (event.key.length === 1 && !event.ctrlKey && !event.metaKey && !event.altKey) typeahead(event.key);
        else return;
    }
    event.preventDefault();
  }

  function onItemPointerMove(index: number, event: PointerEvent) {
    const element = event.currentTarget as HTMLElement;
    if (document.activeElement !== element) element.focus({ preventScroll: true });
    clearTimeout(hoverTimer);
    const item = items[index];
    if (openSubmenu && openSubmenu.index === index) return;
    hoverTimer = setTimeout(() => {
      if (isEntry(item) && item.kind === "submenu" && !item.disabled) openSubmenu = { index, byKeyboard: false };
      else openSubmenu = null;
    }, SUBMENU_HOVER_DELAY_MS);
  }

  /** Leaving the panel with the mouse clears the hover highlight (the highlighted item is the
   * focused one), as native menus do. While a submenu is open the pointer is on its way there,
   * and the parent item stays marked by `.open`. */
  function onPointerLeave(event: PointerEvent) {
    if (event.pointerType !== "mouse" || openSubmenu) return;
    clearTimeout(hoverTimer);
    if (panel && document.activeElement !== panel && panel.contains(document.activeElement)) {
      panel.focus({ preventScroll: true });
    }
  }

  $effect(() => {
    if (!panel) return;
    if (focusFirst) focusEntry(enabledPosition(-1, 1));
    else panel.focus({ preventScroll: true });
    return () => {
      clearTimeout(hoverTimer);
      clearTimeout(typedTimer);
    };
  });
</script>

<div
  bind:this={panel}
  role="menu"
  tabindex="-1"
  aria-label={label}
  class="menu"
  use:portal
  use:floating={{
    anchor,
    placement: nested ? "right-start" : placement,
    offset: nested ? SUBMENU_OFFSET_PX : OFFSET_PX,
    alignOffset: nested ? SUBMENU_ALIGN_PX : alignOffset,
  }}
  use:layer={{ kind: "popover", anchor: anchorElement, onDismiss: dismiss }}
  transition:popIn
  {onkeydown}
  onpointerleave={onPointerLeave}
>
  {#each items as item, index (item.id ?? index)}
    {#if item.kind === "separator"}
      <div role="separator" class="separator"></div>
    {:else if item.kind === "heading"}
      <div role="presentation" class="heading" id="{id}-heading-{index}">{item.label}</div>
    {:else}
      {@const role =
        item.kind === "checkbox" ? "menuitemcheckbox" : item.kind === "radio" ? "menuitemradio" : "menuitem"}
      <button
        type="button"
        {role}
        class={["item", item.danger && "danger", openSubmenu?.index === index && "open"]}
        data-index={index}
        tabindex="-1"
        aria-disabled={item.disabled || undefined}
        aria-checked={item.kind === "checkbox" || item.kind === "radio" ? item.checked : undefined}
        aria-haspopup={item.kind === "submenu" ? "menu" : undefined}
        aria-expanded={item.kind === "submenu" ? openSubmenu?.index === index : undefined}
        onclick={() => activate(index, false)}
        onpointermove={(event) => onItemPointerMove(index, event)}
      >
        {#if hasLeading}
          <span class="leading">
            {#if item.kind === "checkbox" && item.checked}
              <Icon name="check" size={ICON_SIZE} />
            {:else if item.kind === "radio" && item.checked}
              <span class="radio-dot"></span>
            {:else if item.icon}
              <Icon name={item.icon} size={ICON_SIZE} />
            {/if}
          </span>
        {/if}
        <span class="text">
          <span class="label">{item.label}</span>
          {#if item.description}<span class="description">{item.description}</span>{/if}
        </span>
        {#if item.kind === "submenu"}
          <Icon name="chevron-right" size={ICON_SIZE} />
        {:else if item.shortcut}
          <span class="shortcut">{item.shortcut}</span>
        {/if}
      </button>
      {#if item.kind === "submenu" && openSubmenu?.index === index}
        {@const trigger = elementFor(index)}
        {#if trigger}
          <MenuPanel
            items={item.items}
            anchor={trigger}
            nested
            focusFirst={openSubmenu.byKeyboard}
            onclose={onSubmenuClose}
          />
        {/if}
      {/if}
    {/if}
  {/each}
</div>

<style>
  .menu {
    min-width: 200px;
    max-width: 360px;
    max-height: 100vh;
    padding: var(--s-2);
    border-radius: var(--r-md);
    background: var(--sunken);
    color: var(--on-sunken);
    box-shadow: var(--shadow-pop-sunken);
    overflow-y: auto;
    transform-origin: top left;
  }

  .menu:global([data-side="top"]) {
    transform-origin: bottom left;
  }

  .menu:global([data-side="right"]) {
    transform-origin: top left;
  }

  .menu:global([data-side="left"]) {
    transform-origin: top right;
  }

  .item {
    display: flex;
    align-items: center;
    gap: var(--s-3);
    width: 100%;
    min-height: var(--ctl-sm);
    padding: var(--s-1) var(--s-3);
    border-radius: var(--r-sm);
    text-align: left;
    transition:
      background-color var(--dur-1) var(--ease-out),
      color var(--dur-1) var(--ease-out);
  }

  .item:focus,
  .item.open {
    outline: none;
    box-shadow: none;
    background: var(--accent);
    color: var(--on-accent);
  }

  .item.danger {
    color: var(--red);
  }

  .item.danger:focus,
  .item.danger.open {
    background: var(--danger);
    color: var(--on-red);
  }

  .item[aria-disabled="true"] {
    color: var(--on-sunken-soft);
    cursor: not-allowed;
    background-image: repeating-linear-gradient(
      135deg,
      transparent 0 5px,
      color-mix(in srgb, var(--on-sunken) 10%, transparent) 5px 8px
    );
  }

  .item[aria-disabled="true"]:focus {
    background-color: transparent;
    color: var(--on-sunken-soft);
  }

  .leading {
    display: grid;
    place-items: center;
    flex: none;
    width: 20px;
  }

  .radio-dot {
    width: 8px;
    height: 8px;
    border-radius: var(--r-pill);
    background: currentColor;
  }

  .text {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
  }

  .label {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .description {
    display: -webkit-box;
    overflow: hidden;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    font-size: var(--fs-sm);
    opacity: 0.75;
  }

  .item:has(.description) {
    padding-block: var(--s-2);
  }

  .shortcut {
    padding-left: var(--s-4);
    font-family: var(--font-mono);
    font-size: var(--fs-sm);
    opacity: 0.7;
  }

  .separator {
    height: 2px;
    margin: var(--s-2) var(--s-3);
    border-radius: var(--r-pill);
    background: var(--sunken-2);
  }

  .heading {
    padding: var(--s-2) var(--s-3) var(--s-1);
    color: var(--on-sunken-soft);
    font-family: var(--font-display);
    font-stretch: var(--display-stretch);
    font-size: var(--fs-xs);
    font-weight: 700;
    letter-spacing: 0.08em;
    text-transform: uppercase;
  }
</style>
