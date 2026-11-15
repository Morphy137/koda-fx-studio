<script lang="ts">
  import type { Snippet } from "svelte";
  import type { HTMLAttributes } from "svelte/elements";
  import { hueStyle, type Hue } from "../hue";
  import Icon from "../icons/Icon.svelte";
  import type { IconName } from "../icons/shapes";

  interface Props extends Omit<HTMLAttributes<HTMLDivElement>, "children" | "title"> {
    icon?: IconName;
    title: string;
    description?: string;
    hue?: Hue;
    /** Call-to-action, usually a Button. */
    action?: Snippet;
  }

  const ICON_SIZE = 36;

  let { icon, title, description, hue = "accent", class: className, style, action, ...rest }: Props = $props();
</script>

<div class={["empty", className]} style="{hueStyle(hue)}{style ?? ''}" {...rest}>
  {#if icon}
    <span class="badge"><Icon name={icon} size={ICON_SIZE} /></span>
  {/if}
  <p class="display title">{title}</p>
  {#if description}<p class="description">{description}</p>{/if}
  {#if action}<div class="action">{@render action()}</div>{/if}
</div>

<style>
  .empty {
    display: grid;
    justify-items: center;
    gap: var(--s-2);
    padding: var(--s-6) var(--s-5);
    text-align: center;
  }

  .badge {
    display: grid;
    place-items: center;
    width: 76px;
    height: 76px;
    margin-bottom: var(--s-2);
    border-radius: var(--r-xl);
    background: var(--c);
    color: var(--on-c);
    box-shadow: 0 var(--lift-2) 0 var(--c-deep);
    transform: rotate(-4deg);
  }

  .description {
    max-width: 38ch;
    color: var(--ink-soft);
  }

  .action {
    margin-top: var(--s-3);
  }
</style>
