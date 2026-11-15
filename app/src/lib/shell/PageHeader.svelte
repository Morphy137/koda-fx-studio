<script lang="ts">
  // The title row every screen starts with: a coloured icon block and the screen name in display
  // type, with room for actions on the right.
  import type { Snippet } from "svelte";
  import { Icon, hueStyle, type Hue, type IconName } from "$lib/ui";

  interface Props {
    title: string;
    icon: IconName;
    hue?: Hue;
    /** Controls aligned to the end of the row. */
    actions?: Snippet;
  }

  const ICON_SIZE = 26;

  let { title, icon, hue = "accent", actions }: Props = $props();
</script>

<header class="page-header">
  <span class="block" style={hueStyle(hue)} aria-hidden="true"><Icon name={icon} size={ICON_SIZE} /></span>
  <h1 class="display-lg title">{title}</h1>
  {#if actions}<div class="actions">{@render actions()}</div>{/if}
</header>

<style>
  .page-header {
    display: flex;
    align-items: center;
    gap: var(--s-3);
    min-height: 52px;
  }

  .block {
    display: grid;
    flex: none;
    place-items: center;
    width: 48px;
    height: 48px;
    border-radius: var(--r-lg);
    background: var(--c);
    color: var(--on-c);
    box-shadow: 0 var(--lift-2) 0 var(--c-deep);
    transform: rotate(-4deg);
  }

  .title {
    flex: 1;
    min-width: 0;
    padding-top: 3px;
    font-size: var(--fs-3xl);
    line-height: 1;
  }

  .actions {
    display: flex;
    flex: none;
    align-items: center;
    gap: var(--s-2);
  }
</style>
