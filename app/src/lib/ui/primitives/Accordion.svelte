<script lang="ts">
  import type { Snippet } from "svelte";
  import type { HTMLAttributes } from "svelte/elements";
  import Icon from "../icons/Icon.svelte";
  import type { IconName } from "../icons/shapes";
  import Collapsible from "./Collapsible.svelte";

  export interface AccordionItem {
    id: string;
    title: string;
    icon?: IconName;
    disabled?: boolean;
  }

  interface Props extends Omit<HTMLAttributes<HTMLDivElement>, "children" | "onchange"> {
    items: AccordionItem[];
    /** Ids of the open items. */
    value?: string[];
    /** Allow several items open at once. */
    multiple?: boolean;
    onchange?: (value: string[]) => void;
    /** Content of an item. */
    panel: Snippet<[AccordionItem]>;
  }

  const ICON_SIZE = 20;

  let { items, value = $bindable([]), multiple = false, class: className, onchange, panel, ...rest }: Props = $props();

  let root: HTMLDivElement | undefined = $state();

  function setOpen(id: string, open: boolean) {
    if (open) value = multiple ? [...value, id] : [id];
    else value = value.filter((entry) => entry !== id);
    onchange?.(value);
  }

  function onkeydown(event: KeyboardEvent) {
    const triggers = Array.from(root?.querySelectorAll<HTMLButtonElement>("button[data-collapsible-trigger]:not(:disabled)") ?? []);
    const current = triggers.indexOf(document.activeElement as HTMLButtonElement);
    if (current < 0) return;
    let next: number;
    if (event.key === "ArrowDown") next = (current + 1) % triggers.length;
    else if (event.key === "ArrowUp") next = (current - 1 + triggers.length) % triggers.length;
    else if (event.key === "Home") next = 0;
    else if (event.key === "End") next = triggers.length - 1;
    else return;
    event.preventDefault();
    triggers[next].focus();
  }
</script>

<!-- Arrow keys are handled for the trigger buttons bubbling up from inside. -->
<div bind:this={root} class={["accordion", className]} role="presentation" {onkeydown} {...rest}>
  {#each items as item (item.id)}
    <Collapsible
      variant="card"
      open={value.includes(item.id)}
      disabled={item.disabled}
      onchange={(open) => setOpen(item.id, open)}
    >
      {#snippet trigger()}
        <span class="title">
          {#if item.icon}<Icon name={item.icon} size={ICON_SIZE} />{/if}
          <span class="display">{item.title}</span>
        </span>
      {/snippet}
      {@render panel(item)}
    </Collapsible>
  {/each}
</div>

<style>
  .accordion {
    display: grid;
    gap: var(--s-3);
  }

  .title {
    display: inline-flex;
    align-items: center;
    gap: var(--s-3);
  }
</style>
