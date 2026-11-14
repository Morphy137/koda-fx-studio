<script lang="ts">
  import type { HTMLButtonAttributes } from "svelte/elements";
  import { hueStyle, type Hue } from "../hue";
  import Icon from "../icons/Icon.svelte";
  import type { IconName } from "../icons/shapes";
  import { floating } from "../layer/floating";
  import { layer, portal } from "../layer/layers";
  import { popIn, press } from "../motion";
  import { stepEnabled } from "./roving";

  export interface SelectOption {
    value: string;
    label: string;
    icon?: IconName;
    /** Any CSS colour, typically a token such as "var(--red)". */
    swatch?: string;
    description?: string;
    disabled?: boolean;
    /** Options sharing a group name are listed under one heading. */
    group?: string;
  }

  /** `class`/`style` and other attributes go to the trigger button. */
  interface Props extends Omit<HTMLButtonAttributes, "value" | "children" | "onchange"> {
    value?: string | null;
    options: SelectOption[];
    placeholder?: string;
    invalid?: boolean;
    /** Hue of the highlighted row. */
    hue?: Hue;
    onchange?: (value: string) => void;
  }

  const LIST_OFFSET_PX = 6;
  const PAGE_STEP = 10;
  const TYPEAHEAD_RESET_MS = 700;
  const ICON_SIZE = 18;

  let {
    value = $bindable(null),
    options,
    placeholder,
    invalid = false,
    hue = "accent",
    disabled = false,
    class: className,
    style,
    onchange,
    onkeydown,
    ...rest
  }: Props = $props();

  const id = $props.id();
  const listId = `${id}-list`;
  const optionId = (index: number) => `${id}-option-${index}`;

  let open = $state(false);
  let active = $state(-1);
  let trigger: HTMLButtonElement | undefined = $state();
  let list: HTMLDivElement | undefined = $state();
  let typed = "";
  let typedTimer: ReturnType<typeof setTimeout> | undefined;

  const selectedIndex = $derived(options.findIndex((option) => option.value === value));
  const selected = $derived(selectedIndex >= 0 ? options[selectedIndex] : null);

  const sections = $derived.by(() => {
    const result: { label?: string; items: { option: SelectOption; index: number }[] }[] = [];
    options.forEach((option, index) => {
      const last = result.at(-1);
      if (last && last.label === option.group) last.items.push({ option, index });
      else result.push({ label: option.group, items: [{ option, index }] });
    });
    return result;
  });

  function openList(preferred: "selected" | "first" | "last" = "selected") {
    if (disabled || open) return;
    open = true;
    if (preferred === "selected" && selectedIndex >= 0 && !options[selectedIndex].disabled) active = selectedIndex;
    else if (preferred === "last") active = stepEnabled(options, options.length, -1);
    else active = stepEnabled(options, -1, 1);
  }

  function closeList() {
    open = false;
    active = -1;
  }

  function choose(index: number) {
    const option = options[index];
    if (!option || option.disabled) return;
    value = option.value;
    onchange?.(option.value);
    closeList();
    trigger?.focus({ preventScroll: true });
  }

  function move(step: 1 | -1, amount = 1) {
    let next = active;
    for (let i = 0; i < amount; i++) {
      const candidate = stepEnabled(options, next, step);
      if (candidate < 0) return;
      const wrapped = step === 1 ? candidate <= next : candidate >= next;
      if (wrapped && amount > 1) break;
      next = candidate;
    }
    active = next;
  }

  function typeahead(char: string) {
    clearTimeout(typedTimer);
    typed += char.toLowerCase();
    typedTimer = setTimeout(() => (typed = ""), TYPEAHEAD_RESET_MS);
    const start = typed.length === 1 ? active : active - 1;
    for (let offset = 1; offset <= options.length; offset++) {
      const index = (start + offset + options.length) % options.length;
      const option = options[index];
      if (!option.disabled && option.label.toLowerCase().startsWith(typed)) {
        openList();
        active = index;
        return;
      }
    }
  }

  function handleKeydown(event: KeyboardEvent & { currentTarget: EventTarget & HTMLButtonElement }) {
    onkeydown?.(event);
    if (event.defaultPrevented || disabled) return;
    if (!open) {
      if (event.key === "ArrowDown" || event.key === "Enter" || event.key === " ") openList();
      else if (event.key === "ArrowUp") openList("last");
      else if (event.key.length === 1 && !event.ctrlKey && !event.metaKey && !event.altKey) typeahead(event.key);
      else return;
      event.preventDefault();
      return;
    }
    switch (event.key) {
      case "ArrowDown":
        move(1);
        break;
      case "ArrowUp":
        if (event.altKey) closeList();
        else move(-1);
        break;
      case "PageDown":
        move(1, PAGE_STEP);
        break;
      case "PageUp":
        move(-1, PAGE_STEP);
        break;
      case "Home":
        active = stepEnabled(options, -1, 1);
        break;
      case "End":
        active = stepEnabled(options, options.length, -1);
        break;
      case "Enter":
        choose(active);
        break;
      case " ":
        if (typed) typeahead(" ");
        else choose(active);
        break;
      case "Tab":
        closeList();
        return;
      default:
        if (event.key.length === 1 && !event.ctrlKey && !event.metaKey && !event.altKey) typeahead(event.key);
        else return;
    }
    event.preventDefault();
  }

  $effect(() => {
    if (open && active >= 0) list?.querySelector(`#${CSS.escape(optionId(active))}`)?.scrollIntoView({ block: "nearest" });
  });
</script>

<button
  bind:this={trigger}
  type="button"
  role="combobox"
  aria-haspopup="listbox"
  aria-expanded={open}
  aria-controls={open ? listId : undefined}
  aria-activedescendant={open && active >= 0 ? optionId(active) : undefined}
  aria-invalid={invalid || undefined}
  class={["select", "slab", invalid && "invalid", open && "open", disabled && "hatched", className]}
  style="{hueStyle(hue)}{style ?? ''}"
  {disabled}
  onclick={() => (open ? closeList() : openList())}
  onkeydown={handleKeydown}
  use:press
  {...rest}
>
  <span class="value">
    {#if selected}
      {#if selected.swatch}<span class="swatch" style:background={selected.swatch}></span>{/if}
      {#if selected.icon}<Icon name={selected.icon} size={ICON_SIZE} />{/if}
      <span class="text">{selected.label}</span>
    {:else}
      <span class="text placeholder">{placeholder}</span>
    {/if}
  </span>
  <span class="caret"><Icon name="chevron-down" size={ICON_SIZE} /></span>
</button>

{#if open}
  <div
    bind:this={list}
    id={listId}
    role="listbox"
    tabindex="-1"
    aria-label={rest["aria-label"]}
    class="list"
    use:portal
    use:floating={{ anchor: trigger ?? null, placement: "bottom-start", offset: LIST_OFFSET_PX, matchWidth: true }}
    use:layer={{ kind: "popover", anchor: trigger ?? null, onDismiss: closeList }}
    transition:popIn
    style={hueStyle(hue)}
  >
    {#each sections as section, sectionIndex (sectionIndex)}
      <div role="group" aria-labelledby={section.label ? `${id}-group-${sectionIndex}` : undefined}>
        {#if section.label}
          <div class="group-label" id="{id}-group-{sectionIndex}">{section.label}</div>
        {/if}
        {#each section.items as { option, index } (option.value)}
          <!-- svelte-ignore a11y_click_events_have_key_events -->
          <div
            id={optionId(index)}
            role="option"
            tabindex="-1"
            aria-selected={index === selectedIndex}
            aria-disabled={option.disabled || undefined}
            class={["option", index === active && "active", option.disabled && "disabled"]}
            onpointermove={() => !option.disabled && (active = index)}
            onpointerdown={(event) => event.preventDefault()}
            onclick={() => choose(index)}
          >
            {#if option.swatch}<span class="swatch" style:background={option.swatch}></span>{/if}
            {#if option.icon}<Icon name={option.icon} size={ICON_SIZE} />{/if}
            <span class="option-text">
              <span class="option-label">{option.label}</span>
              {#if option.description}<span class="option-description">{option.description}</span>{/if}
            </span>
            {#if index === selectedIndex}<Icon name="check" size={ICON_SIZE} />{/if}
          </div>
        {/each}
      </div>
    {/each}
  </div>
{/if}

<style>
  .select {
    display: inline-flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--s-3);
    min-width: 160px;
    min-height: var(--ctl-md);
    padding: 0 var(--s-3) 0 var(--s-4);
    border-radius: var(--r-pill);
    background: var(--sunken);
    color: var(--on-sunken);
    --shade: var(--shadow-color);
    text-align: left;
  }

  .select.invalid {
    --shade: var(--danger-deep);
  }

  .value {
    display: inline-flex;
    align-items: center;
    gap: var(--s-2);
    min-width: 0;
  }

  .text {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .placeholder {
    color: var(--on-sunken-soft);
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

  .swatch {
    flex: none;
    width: 14px;
    height: 14px;
    border-radius: var(--r-pill);
    box-shadow: 0 var(--lift-1) 0 color-mix(in srgb, black 30%, transparent);
  }

  .list {
    max-height: min(var(--available, 320px), 320px);
    padding: var(--s-2);
    border-radius: var(--r-md);
    background: var(--sunken);
    color: var(--on-sunken);
    box-shadow: var(--shadow-pop-sunken);
    overflow-y: auto;
    transform-origin: top center;
  }

  .list[data-side="top"] {
    transform-origin: bottom center;
  }

  .group-label {
    padding: var(--s-2) var(--s-3) var(--s-1);
    color: var(--on-sunken-soft);
    font-family: var(--font-display);
    font-stretch: var(--display-stretch);
    font-size: var(--fs-xs);
    font-weight: 700;
    letter-spacing: 0.08em;
    text-transform: uppercase;
  }

  .option {
    display: flex;
    align-items: center;
    gap: var(--s-2);
    min-height: var(--ctl-sm);
    padding: var(--s-1) var(--s-3);
    border-radius: var(--r-sm);
    cursor: pointer;
    transition:
      background-color var(--dur-1) var(--ease-out),
      color var(--dur-1) var(--ease-out);
  }

  .option-text {
    display: grid;
    flex: 1;
    min-width: 0;
  }

  .option-label {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .option-description {
    color: var(--on-sunken-soft);
    font-size: var(--fs-sm);
  }

  .option.active {
    background: var(--c);
    color: var(--on-c);
  }

  .option.active .option-description {
    color: inherit;
    opacity: 0.8;
  }

  .option[aria-selected="true"] .option-label {
    font-weight: 700;
  }

  .option.disabled {
    color: var(--on-sunken-soft);
    cursor: not-allowed;
    background-image: repeating-linear-gradient(
      135deg,
      transparent 0 5px,
      color-mix(in srgb, var(--on-sunken) 10%, transparent) 5px 8px
    );
  }
</style>
