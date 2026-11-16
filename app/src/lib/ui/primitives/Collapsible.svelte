<script lang="ts">
  import type { Snippet } from "svelte";
  import type { HTMLAttributes } from "svelte/elements";
  import Icon from "../icons/Icon.svelte";
  import { press } from "../motion";

  interface Props extends Omit<HTMLAttributes<HTMLDivElement>, "children" | "onchange"> {
    open?: boolean;
    disabled?: boolean;
    /** "card" draws a surface block around trigger and content. */
    variant?: "plain" | "card";
    onchange?: (open: boolean) => void;
    /** Trigger content; receives the open state. */
    trigger: Snippet<[{ open: boolean }]>;
    children: Snippet;
  }

  const CHEVRON_SIZE = 20;

  let {
    open = $bindable(false),
    disabled = false,
    variant = "plain",
    class: className,
    onchange,
    trigger,
    children,
    ...rest
  }: Props = $props();

  const id = $props.id();
  // Defer mounting collapsed children until first expand so hidden folds stay cheap on route mount,
  // while keeping content alive after first open so close transitions remain smooth.
  let hasOpened = $state(false);

  $effect(() => {
    if (open) hasOpened = true;
  });

  function toggle() {
    if (disabled) return;
    open = !open;
    if (open) hasOpened = true;
    onchange?.(open);
  }
</script>

<div class={["collapsible", variant, open && "open", className]} {...rest}>
  <button
    type="button"
    class="trigger"
    id="{id}-trigger"
    data-collapsible-trigger
    aria-expanded={open}
    aria-controls="{id}-region"
    {disabled}
    onclick={toggle}
    use:press
  >
    <span class="trigger-content">{@render trigger({ open })}</span>
    <span class="chevron"><Icon name="chevron-down" size={CHEVRON_SIZE} /></span>
  </button>
  <div class="region" id="{id}-region" role="region" aria-labelledby="{id}-trigger" inert={!open}>
    <div class="clip">
      <div class="content">
        {#if open || hasOpened}
          {@render children()}
        {/if}
      </div>
    </div>
  </div>
</div>

<style>
  .collapsible {
    min-width: 0;
  }

  .card {
    border-radius: var(--r-lg);
    /* On a panel the card takes the panel's contrasting tone; alone on the page it is a surface. */
    background: var(--nested-fill, var(--surface));
    box-shadow: var(--shadow-panel);
  }

  .trigger {
    display: flex;
    align-items: center;
    gap: var(--s-3);
    width: 100%;
    min-height: var(--ctl-md);
    padding: var(--s-2) var(--s-3);
    border-radius: var(--r-md);
    transition: background-color var(--dur-2) var(--ease-out);
  }

  .card .trigger {
    padding: var(--s-2) var(--s-4);
    border-radius: var(--r-lg);
  }

  .trigger:hover:not(:disabled) {
    background: color-mix(in srgb, var(--ink) 6%, transparent);
  }

  .trigger:disabled {
    color: var(--ink-faint);
  }

  /* A flex row, not an inline span: inline content would sit on the body font's baseline strut
     and ride above the centre (by about 3 px next to an icon). */
  .trigger-content {
    display: flex;
    flex: 1;
    align-items: center;
    min-width: 0;
  }

  /* Upper-case display titles reserve descender room they never use; trimming the line box to
     the cap height centres the letters themselves, not the font's line box. */
  .trigger-content :global(:is(.display, .display-sm, .display-lg)) {
    text-box: trim-both cap alphabetic;
  }

  .chevron {
    display: grid;
    transition: transform var(--dur-3) var(--ease-spring);
  }

  .open .chevron {
    transform: rotate(180deg);
  }

  /* Height animates through the grid track, so the content size is never measured in JS. */
  .region {
    display: grid;
    grid-template-rows: 0fr;
    visibility: hidden;
    transition:
      grid-template-rows var(--dur-3) var(--ease-out),
      visibility 0s linear var(--dur-3);
  }

  .open .region {
    grid-template-rows: 1fr;
    visibility: visible;
    transition-delay: 0s;
  }

  .clip {
    min-height: 0;
    overflow: hidden;
  }

  .content {
    padding: var(--s-2) var(--s-3) var(--s-3);
  }

  .card .content {
    padding: var(--s-1) var(--s-4) var(--s-4);
  }
</style>
