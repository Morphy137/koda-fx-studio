<script lang="ts">
  import type { Snippet } from "svelte";
  import type { Point } from "../layer/position";
  import Menu from "./Menu.svelte";
  import type { MenuItem } from "./menu-types";

  interface Props {
    items: MenuItem[];
    /** Accessible name of the menu. */
    label?: string;
    disabled?: boolean;
    /** The area that opens the menu on right-click, Shift+F10 or the menu key. */
    children: Snippet;
  }

  let { items, label, disabled = false, children }: Props = $props();

  let open = $state(false);
  let point = $state<Point | null>(null);
  let byKeyboard = $state(false);

  function openAt(next: Point, keyboard: boolean) {
    point = next;
    byKeyboard = keyboard;
    open = true;
  }

  function oncontextmenu(event: MouseEvent) {
    if (disabled) return;
    event.preventDefault();
    openAt({ x: event.clientX, y: event.clientY }, false);
  }

  function onkeydown(event: KeyboardEvent) {
    const isMenuKey = event.key === "ContextMenu" || (event.key === "F10" && event.shiftKey);
    if (disabled || !isMenuKey || !(event.target instanceof HTMLElement)) return;
    event.preventDefault();
    const rect = event.target.getBoundingClientRect();
    openAt({ x: rect.left + Math.min(rect.width / 2, 24), y: rect.bottom }, true);
  }
</script>

<!-- A transparent wrapper: it only listens for the events bubbling up from the area. -->
<div class="context-area" role="presentation" {oncontextmenu} {onkeydown}>
  {@render children()}
</div>
<Menu bind:open anchor={point} {items} {label} focusFirst={byKeyboard} />

<style>
  .context-area {
    display: contents;
  }
</style>
