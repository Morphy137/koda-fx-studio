<script lang="ts">
  import { untrack } from "svelte";
  import type { Anchor } from "../layer/floating";
  import type { Placement } from "../layer/position";
  import MenuPanel from "./MenuPanel.svelte";
  import type { MenuItem } from "./menu-types";

  interface Props {
    open?: boolean;
    /** The trigger element (or a screen point). */
    anchor: Anchor | null;
    items: MenuItem[];
    placement?: Placement;
    /** Accessible name of the menu. */
    label?: string;
    /** Focus the first item on open. Defaults to true when the trigger was opened with the keyboard. */
    focusFirst?: boolean;
    onclose?: () => void;
  }

  let {
    open = $bindable(false),
    anchor,
    items,
    placement = "bottom-start",
    label,
    focusFirst,
    onclose,
  }: Props = $props();

  let keyboardOpen = $state(false);

  // Decided at the moment the menu opens, while the trigger still shows how it was activated.
  $effect.pre(() => {
    if (!open) return;
    keyboardOpen = untrack(
      () => focusFirst ?? (anchor instanceof HTMLElement && anchor.matches(":focus-visible")),
    );
  });

  function close() {
    open = false;
    const trigger = anchor instanceof HTMLElement ? anchor : null;
    onclose?.();
    trigger?.focus({ preventScroll: true });
  }
</script>

{#if open && anchor}
  <MenuPanel {items} {anchor} {placement} {label} focusFirst={keyboardOpen} onclose={close} />
{/if}
