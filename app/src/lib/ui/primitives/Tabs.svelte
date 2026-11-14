<script lang="ts">
  import type { Snippet } from "svelte";
  import type { HTMLAttributes } from "svelte/elements";
  import { hueStyle, type Hue } from "../hue";
  import Icon from "../icons/Icon.svelte";
  import type { IconName } from "../icons/shapes";
  import { press } from "../motion";
  import { trackActive } from "./indicator";
  import { targetIndex } from "./roving";

  export interface TabItem {
    value: string;
    label: string;
    icon?: IconName;
    disabled?: boolean;
    /** Short count or marker shown after the label. */
    badge?: string | number;
  }

  interface Props extends Omit<HTMLAttributes<HTMLDivElement>, "children" | "onchange"> {
    value?: string;
    tabs: TabItem[];
    hue?: Hue;
    /** "auto" activates a tab as soon as it receives arrow-key focus; "manual" waits for Enter/Space. */
    activation?: "auto" | "manual";
    onchange?: (value: string) => void;
    /** Renders the content of the active tab. */
    panel?: Snippet<[string]>;
  }

  const ICON_SIZE = 18;

  let {
    value = $bindable(),
    tabs,
    hue = "accent",
    activation = "auto",
    class: className,
    style,
    onchange,
    panel,
    ...rest
  }: Props = $props();

  const baseId = $props.id();
  const buttons: HTMLButtonElement[] = [];
  const current = $derived(tabs.some((tab) => tab.value === value) ? value : tabs.find((tab) => !tab.disabled)?.value);

  function activate(next: string) {
    if (next === value) return;
    value = next;
    onchange?.(next);
  }

  function onkeydown(event: KeyboardEvent, index: number) {
    const target = targetIndex(event, tabs, index, "horizontal");
    if (target === null || target < 0) return;
    event.preventDefault();
    buttons[target]?.focus();
    if (activation === "auto") activate(tabs[target].value);
  }
</script>

<div class={["tabs", className]} style="{hueStyle(hue)}{style ?? ''}" {...rest}>
  <div class="list" role="tablist" use:trackActive={'[aria-selected="true"]'}>
    <span class="indicator" aria-hidden="true"></span>
    {#each tabs as tab, index (tab.value)}
      <button
        bind:this={buttons[index]}
        type="button"
        role="tab"
        id="{baseId}-tab-{tab.value}"
        class="tab"
        aria-selected={tab.value === current}
        aria-controls={panel ? `${baseId}-panel-${tab.value}` : undefined}
        tabindex={tab.value === current ? 0 : -1}
        disabled={tab.disabled}
        onclick={() => activate(tab.value)}
        onkeydown={(event) => onkeydown(event, index)}
        use:press
      >
        {#if tab.icon}<Icon name={tab.icon} size={ICON_SIZE} />{/if}
        <span class="text">{tab.label}</span>
        {#if tab.badge !== undefined}<span class="badge">{tab.badge}</span>{/if}
      </button>
    {/each}
  </div>
  {#if panel && current !== undefined}
    <div
      role="tabpanel"
      id="{baseId}-panel-{current}"
      aria-labelledby="{baseId}-tab-{current}"
      class="panel"
      tabindex="-1"
    >
      {@render panel(current)}
    </div>
  {/if}
</div>

<style>
  .tabs {
    display: flex;
    flex-direction: column;
    gap: var(--s-4);
    min-width: 0;
  }

  .list {
    --inset: 5px;
    position: relative;
    display: flex;
    align-self: flex-start;
    max-width: 100%;
    padding: var(--inset);
    border-radius: var(--r-lg);
    background: var(--sunken);
    color: var(--on-sunken-soft);
    box-shadow: 0 var(--lift-1) 0 var(--shadow-color);
    overflow-x: auto;
    scrollbar-width: none;
  }

  .indicator {
    position: absolute;
    top: var(--inset);
    left: 0;
    width: var(--ind-w, 0);
    /* Shorter by its own hard shadow, so face plus shadow sit centred in the list. */
    height: calc(100% - var(--inset) * 2 - var(--lift-2));
    translate: var(--ind-x, 0) 0;
    border-radius: var(--r-md);
    background: var(--c);
    box-shadow: 0 var(--lift-2) 0 var(--c-deep);
    pointer-events: none;
  }

  .list[data-indicator="ready"] .indicator {
    transition:
      translate var(--dur-3) var(--ease-spring),
      width var(--dur-3) var(--ease-spring),
      background-color var(--dur-2) var(--ease-out);
  }

  .list[data-indicator-visible="false"] .indicator {
    visibility: hidden;
  }

  .tab {
    position: relative;
    display: inline-flex;
    align-items: center;
    gap: var(--s-2);
    flex: none;
    height: calc(var(--ctl-md) + 2px);
    padding: 0 var(--s-5);
    border-radius: var(--r-md);
    font-family: var(--font-display);
    font-stretch: var(--display-stretch);
    font-size: var(--fs-lg);
    font-weight: 700;
    letter-spacing: var(--display-tracking);
    text-transform: uppercase;
    white-space: nowrap;
    transition: color var(--dur-2) var(--ease-out);
  }

  .tab:hover:not(:disabled):not([aria-selected="true"]) {
    color: var(--on-sunken);
  }

  .tab[aria-selected="true"] {
    color: var(--on-c);
  }

  /* The selected block sits half its hard shadow higher; its icon and label rise with it so
   * they stay centred on the coloured face. */
  .tab > :global(*) {
    transition: translate var(--dur-2) var(--ease-out);
  }

  .tab[aria-selected="true"] > :global(*) {
    translate: 0 calc(var(--lift-2) / -2);
  }

  .tab:disabled {
    opacity: 0.45;
  }

  .text {
    line-height: 1;
    text-box: trim-both cap alphabetic;
  }

  .badge {
    min-width: 20px;
    padding: 2px 6px;
    border-radius: var(--r-pill);
    background: color-mix(in srgb, currentColor 22%, transparent);
    font-size: var(--fs-xs);
    line-height: 1.2;
    text-align: center;
  }

  .panel:focus-visible {
    border-radius: var(--r-md);
  }
</style>
