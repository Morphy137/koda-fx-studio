<script lang="ts" module>
  import type { Hue } from "../hue";

  export interface ItemPickerOption {
    value: string;
    label: string;
    meta?: string;
    badge?: string;
    badgeHue?: Hue;
    removable?: boolean;
  }
</script>

<script lang="ts">
  // Combines a sunken rectangular picker trigger with optional replace/remove actions and a
  // disclosure dropdown listing selectable items, inline delete buttons and a sticky add footer.
  import { tick } from "svelte";
  import { hueStyle } from "../hue";
  import Icon from "../icons/Icon.svelte";
  import { focusableIn } from "../layer/focus";
  import { floating } from "../layer/floating";
  import { layer, portal, type DismissReason } from "../layer/layers";
  import { popIn, press } from "../motion";
  import Badge from "./Badge.svelte";
  import IconButton from "./IconButton.svelte";
  import { tooltip } from "./tooltip-state.svelte";

  interface Props {
    value: string | null;
    items: ItemPickerOption[];
    placeholder: string;
    noneLabel?: string;
    addLabel: string;
    label: string;
    removeItemLabel?: (item: ItemPickerOption) => string;
    replaceLabel?: string;
    removeLabel?: string;
    hue?: Hue;
    busy?: boolean;
    disabled?: boolean;
    onchange?: (value: string | null) => void;
    onadd?: () => void;
    onreplace?: (value: string) => void;
    onremove?: (value: string) => void | Promise<void>;
    class?: string;
  }

  const PANEL_OFFSET_PX = 6;
  const CARET_ICON_SIZE = 18;
  const ROW_ICON_SIZE = 16;

  let {
    value,
    items,
    placeholder,
    noneLabel,
    addLabel,
    label,
    removeItemLabel,
    replaceLabel,
    removeLabel,
    hue = "accent",
    busy = false,
    disabled = false,
    onchange,
    onadd,
    onreplace,
    onremove,
    class: className,
  }: Props = $props();

  const id = $props.id();
  const panelId = `${id}-panel`;

  let open = $state(false);
  let trigger = $state<HTMLButtonElement>();
  let panel = $state<HTMLDivElement>();
  let labelTruncated = $state(false);
  let triggerWidth = $state(0);
  let focusTargetOnOpen = $state<"selected" | "first" | null>(null);

  const selected = $derived(value !== null ? (items.find((item) => item.value === value) ?? null) : null);
  const triggerText = $derived(selected ? selected.label : placeholder);
  const triggerAriaLabel = $derived(selected ? `${label}: ${selected.label}` : label);
  const canRemoveSelected = $derived(Boolean(selected && selected.removable !== false));

  function observeTriggerWidth(node: HTMLElement) {
    const measure = () => {
      const next = node.getBoundingClientRect().width;
      if (triggerWidth !== next) triggerWidth = next;
    };
    const observer = new ResizeObserver(measure);
    observer.observe(node);
    measure();
    return {
      destroy() {
        observer.disconnect();
      },
    };
  }

  function observeTruncation(node: HTMLElement, text: string) {
    let rafId: number | undefined;
    const measure = () => {
      const next = node.scrollWidth > node.clientWidth;
      if (labelTruncated !== next) labelTruncated = next;
    };
    const schedule = () => {
      if (rafId !== undefined) cancelAnimationFrame(rafId);
      rafId = requestAnimationFrame(() => {
        rafId = undefined;
        measure();
      });
    };
    const observer = new ResizeObserver(schedule);
    observer.observe(node);
    schedule();
    return {
      update(nextText: string) {
        void nextText;
        schedule();
      },
      destroy() {
        if (rafId !== undefined) cancelAnimationFrame(rafId);
        observer.disconnect();
      },
    };
  }

  function openPanel(focusMode: "selected" | "first" | null = null) {
    if (disabled || open) return;
    focusTargetOnOpen = focusMode;
    open = true;
  }

  function close(reason?: DismissReason | "action") {
    const shouldRestore =
      reason === "escape" || reason === "action" || (panel?.contains(document.activeElement) ?? false);
    open = false;
    focusTargetOnOpen = null;
    if (shouldRestore) trigger?.focus({ preventScroll: true });
  }

  function selectOption(nextValue: string | null) {
    onchange?.(nextValue);
    close("action");
  }

  function triggerAdd() {
    close("action");
    onadd?.();
  }

  async function removeFromList(itemValue: string) {
    const active = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const hadFocusInPanel = Boolean(active && panel?.contains(active));
    const prevButtons = hadFocusInPanel && panel ? focusableIn(panel) : [];
    const prevIndex = active ? prevButtons.indexOf(active) : -1;
    try {
      await onremove?.(itemValue);
    } finally {
      await tick();
      if (open && hadFocusInPanel && panel && !panel.contains(document.activeElement)) {
        const buttons = focusableIn(panel);
        if (buttons.length > 0) {
          const targetIndex = Math.min(Math.max(prevIndex, 0), buttons.length - 1);
          buttons[targetIndex].focus({ preventScroll: true });
        }
      }
    }
  }

  function focusInitialPanelControl(mode: "selected" | "first") {
    if (!panel) return;
    const target =
      (mode === "selected" ? panel.querySelector<HTMLButtonElement>("button.item-select.selected:not(:disabled)") : null) ??
      focusableIn(panel)[0];
    target?.focus({ preventScroll: true });
  }

  function onTriggerKeydown(event: KeyboardEvent) {
    if (disabled) return;
    if (!open) {
      if (event.key === "ArrowDown") {
        event.preventDefault();
        openPanel("selected");
      }
      return;
    }
    if (event.key === "ArrowDown" || (event.key === "Tab" && !event.shiftKey)) {
      event.preventDefault();
      focusInitialPanelControl("selected");
    }
  }

  function onPanelKeydown(event: KeyboardEvent) {
    if (!panel) return;
    const buttons = focusableIn(panel);
    if (buttons.length === 0) return;

    const current = document.activeElement instanceof HTMLElement ? buttons.indexOf(document.activeElement) : -1;

    if (event.key === "Tab") {
      event.preventDefault();
      if (event.shiftKey) {
        const nextIndex = current <= 0 ? buttons.length - 1 : current - 1;
        buttons[nextIndex].focus();
      } else {
        const nextIndex = current < 0 || current >= buttons.length - 1 ? 0 : current + 1;
        buttons[nextIndex].focus();
      }
      return;
    }

    if (event.key === "ArrowDown") {
      event.preventDefault();
      buttons[(current + 1) % buttons.length].focus();
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      buttons[(current <= 0 ? buttons.length : current) - 1].focus();
    } else if (event.key === "Home") {
      event.preventDefault();
      buttons[0].focus();
    } else if (event.key === "End") {
      event.preventDefault();
      buttons[buttons.length - 1].focus();
    }
  }

  function panelNavigation(node: HTMLElement) {
    node.addEventListener("keydown", onPanelKeydown);
    return {
      destroy() {
        node.removeEventListener("keydown", onPanelKeydown);
      },
    };
  }

  $effect(() => {
    if (disabled && open) open = false;
  });

  $effect(() => {
    if (!open || !panel || !focusTargetOnOpen) return;
    const mode = focusTargetOnOpen;
    focusTargetOnOpen = null;
    const frame = requestAnimationFrame(() => focusInitialPanelControl(mode));
    return () => cancelAnimationFrame(frame);
  });
</script>

<div class={["item-picker", className]} style={hueStyle(hue)}>
  <button
    bind:this={trigger}
    type="button"
    class={["trigger", "slab", open && "open", disabled && "hatched"]}
    {disabled}
    aria-label={triggerAriaLabel}
    aria-expanded={open}
    aria-controls={open ? panelId : undefined}
    onclick={() => (open ? close() : openPanel(trigger?.matches(":focus-visible") ? "selected" : null))}
    onkeydown={onTriggerKeydown}
    use:observeTriggerWidth
    use:press
    use:tooltip={{ text: triggerText, disabled: !labelTruncated }}
  >
    <span class="trigger-main">
      <span class={["trigger-label", !selected && "placeholder"]} use:observeTruncation={triggerText}>
        {triggerText}
      </span>
      {#if selected?.meta}
        <span class="trigger-meta">{selected.meta}</span>
      {/if}
      {#if selected?.badge}
        <Badge class="trigger-badge" hue={selected.badgeHue ?? "accent"} size="sm">{selected.badge}</Badge>
      {/if}
    </span>
    <span class="caret" aria-hidden="true">
      <Icon name="chevron-down" size={CARET_ICON_SIZE} />
    </span>
  </button>

  {#if onreplace}
    <IconButton
      icon="folder-open"
      variant="solid"
      {hue}
      size="sm"
      loading={busy}
      disabled={disabled || !selected}
      label={replaceLabel ?? ""}
      onclick={() => selected && onreplace?.(selected.value)}
    />
  {/if}

  {#if onremove}
    <IconButton
      icon="trash"
      variant="solid"
      hue="ink"
      size="sm"
      disabled={disabled || busy || !canRemoveSelected}
      label={removeLabel ?? ""}
      onclick={() => selected && onremove?.(selected.value)}
    />
  {/if}
</div>

{#if open}
  <div
    bind:this={panel}
    id={panelId}
    role="region"
    aria-label={label}
    class={["picker-panel", items.length === 0 && "empty"]}
    style="{hueStyle(hue)}{triggerWidth > 0 ? `--picker-width: ${triggerWidth}px;` : ''}"
    use:portal
    use:floating={{ anchor: trigger ?? null, placement: "bottom-start", offset: PANEL_OFFSET_PX, matchWidth: true }}
    use:layer={{ kind: "popover", anchor: trigger ?? null, onDismiss: close }}
    use:panelNavigation
    transition:popIn
  >
    {#if items.length === 0}
      <button type="button" class="add-action" disabled={disabled || busy} onclick={triggerAdd}>
        <Icon name="plus" size={ROW_ICON_SIZE} />
        <span>{addLabel}</span>
      </button>
    {:else}
      <div class="items">
        {#if noneLabel}
          <button
            type="button"
            class={["item-select", "none-option", value === null && "selected"]}
            onclick={() => selectOption(null)}
          >
            <span class="check-slot" aria-hidden="true">
              {#if value === null}
                <Icon name="check" size={ROW_ICON_SIZE} />
              {/if}
            </span>
            <span class="item-label">{noneLabel}</span>
          </button>
        {/if}

        {#each items as item (item.value)}
          <div class="item-row">
            <button
              type="button"
              class={["item-select", item.value === value && "selected"]}
              onclick={() => selectOption(item.value)}
            >
              <span class="check-slot" aria-hidden="true">
                {#if item.value === value}
                  <Icon name="check" size={ROW_ICON_SIZE} />
                {/if}
              </span>
              <span class="item-label">{item.label}</span>
              {#if item.meta}
                <span class="item-meta">{item.meta}</span>
              {/if}
              {#if item.badge}
                <Badge class="item-badge" hue={item.badgeHue ?? "accent"} size="sm">{item.badge}</Badge>
              {/if}
            </button>
            {#if onremove && item.removable !== false}
              <button
                type="button"
                class="item-delete"
                disabled={disabled || busy}
                aria-label={removeItemLabel ? removeItemLabel(item) : item.label}
                onclick={(event) => {
                  event.stopPropagation();
                  void removeFromList(item.value);
                }}
              >
                <Icon name="trash" size={ROW_ICON_SIZE} />
              </button>
            {/if}
          </div>
        {/each}
      </div>

      <div class="footer">
        <button type="button" class="add-action" disabled={disabled || busy} onclick={triggerAdd}>
          <Icon name="plus" size={ROW_ICON_SIZE} />
          <span>{addLabel}</span>
        </button>
      </div>
    {/if}
  </div>
{/if}

<style>
  .item-picker {
    display: flex;
    align-items: center;
    gap: var(--s-2);
    min-inline-size: 0;
  }

  .trigger {
    --shade: var(--shadow-color);
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--s-2);
    flex: 1 1 auto;
    min-inline-size: 0;
    min-height: var(--ctl-md);
    padding: 0 var(--s-3);
    border-radius: var(--r-md);
    background: var(--sunken);
    color: var(--on-sunken);
    text-align: left;
  }

  .trigger-main {
    display: flex;
    align-items: center;
    gap: var(--s-2);
    flex: 1 1 auto;
    min-inline-size: 0;
  }

  .trigger-label {
    flex: 0 1 auto;
    min-inline-size: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .placeholder {
    color: var(--on-sunken-soft);
  }

  .trigger-meta {
    flex: none;
    color: var(--on-sunken-soft);
    font-family: var(--font-mono);
    font-size: var(--fs-xs);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }

  .trigger-main :global(.trigger-badge),
  .item-select :global(.item-badge) {
    flex: none;
  }

  .caret {
    display: grid;
    flex: none;
    color: var(--on-sunken-soft);
    transition: transform var(--dur-3) var(--ease-spring);
  }

  .open .caret {
    transform: rotate(180deg);
  }

  .picker-panel {
    box-sizing: border-box;
    display: grid;
    grid-template-rows: minmax(0, 1fr) auto;
    width: min(var(--picker-width, 320px), calc(100vw - 16px));
    min-width: 0 !important;
    max-width: calc(100vw - 16px);
    max-height: min(var(--available, 320px), 320px);
    overflow: hidden;
    border-radius: var(--r-md);
    background: var(--sunken);
    color: var(--on-sunken);
    box-shadow: var(--shadow-pop-sunken);
    transform-origin: top center;
  }

  .picker-panel:global([data-side="top"]) {
    transform-origin: bottom center;
  }

  .picker-panel.empty {
    grid-template-rows: auto;
    padding: var(--s-2);
  }

  .items {
    overflow-y: auto;
    overscroll-behavior: contain;
    padding: var(--s-2);
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--s-1);
    min-inline-size: 0;
  }

  .item-row {
    display: flex;
    align-items: center;
    gap: var(--s-1);
    min-inline-size: 0;
  }

  .item-select {
    display: flex;
    align-items: center;
    gap: var(--s-2);
    flex: 1 1 auto;
    min-inline-size: 0;
    max-width: 100%;
    min-height: var(--ctl-sm);
    padding: var(--s-1) var(--s-2);
    border-radius: var(--r-sm);
    text-align: left;
    transition:
      background-color var(--dur-1) var(--ease-out),
      color var(--dur-1) var(--ease-out);
  }

  .item-select:hover {
    background: var(--sunken-2);
  }

  .item-select.selected {
    background: var(--c);
    color: var(--on-c);
    font-weight: 700;
  }

  .item-select:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
    box-shadow: none;
  }

  .item-select.selected:focus-visible {
    outline-color: var(--on-c);
  }

  .check-slot {
    display: grid;
    place-items: center;
    flex: none;
    width: 16px;
  }

  .item-label {
    flex: 1 1 auto;
    min-inline-size: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .item-meta {
    flex: none;
    font-family: var(--font-mono);
    font-size: var(--fs-xs);
    font-variant-numeric: tabular-nums;
    opacity: 0.78;
    white-space: nowrap;
  }

  .item-delete {
    display: grid;
    place-items: center;
    flex: none;
    width: var(--ctl-sm);
    height: var(--ctl-sm);
    border-radius: var(--r-sm);
    color: var(--on-sunken-soft);
    transition:
      background-color var(--dur-1) var(--ease-out),
      color var(--dur-1) var(--ease-out);
  }

  .item-delete:hover:not(:disabled),
  .item-delete:focus-visible:not(:disabled) {
    background: color-mix(in srgb, var(--danger) 22%, transparent);
    color: var(--danger);
  }

  .item-delete:focus-visible {
    outline: 2px solid var(--danger);
    outline-offset: -2px;
    box-shadow: none;
  }

  .footer {
    padding: var(--s-2);
    border-top: 2px solid var(--sunken-2);
  }

  .add-action {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: var(--s-2);
    width: 100%;
    min-inline-size: 0;
    min-height: var(--ctl-sm);
    padding: var(--s-1) var(--s-3);
    border-radius: var(--r-sm);
    background: var(--sunken-2);
    color: var(--on-sunken);
    font-family: var(--font-display);
    font-stretch: var(--display-stretch);
    font-size: var(--fs-sm);
    font-weight: 700;
    letter-spacing: var(--display-tracking);
    text-transform: uppercase;
    transition:
      background-color var(--dur-1) var(--ease-out),
      color var(--dur-1) var(--ease-out);
  }

  .add-action :global(svg) {
    flex: none;
  }

  .add-action span {
    min-inline-size: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .add-action:hover:not(:disabled),
  .add-action:focus-visible:not(:disabled) {
    background: var(--c);
    color: var(--on-c);
  }

  .item-delete:disabled,
  .add-action:disabled {
    opacity: 0.5;
  }

  .add-action:focus-visible {
    outline: 2px solid var(--on-c);
    outline-offset: -2px;
    box-shadow: none;
  }
</style>
