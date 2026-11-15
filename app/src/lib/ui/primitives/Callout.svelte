<script lang="ts">
  import type { Snippet } from "svelte";
  import type { HTMLAttributes } from "svelte/elements";
  import { hueStyle, type Hue } from "../hue";
  import Icon from "../icons/Icon.svelte";
  import type { IconName } from "../icons/shapes";

  type Pointer = "none" | `${"top" | "bottom"}-${"start" | "center" | "end"}`;

  interface Props extends Omit<HTMLAttributes<HTMLDivElement>, "children" | "title"> {
    /** Semantic colour (ok, warn, danger, info) or any hue. */
    variant?: Hue;
    icon?: IconName;
    title?: string;
    /** Little speech-bubble tail and where it sits. */
    pointer?: Pointer;
    children?: Snippet;
  }

  const DEFAULT_ICONS: Partial<Record<Hue, IconName>> = {
    ok: "check",
    warn: "warning",
    danger: "error",
    info: "info",
  };
  const ICON_SIZE = 22;

  let { variant = "info", icon, title, pointer = "none", class: className, style, children, ...rest }: Props = $props();

  const iconName = $derived(icon ?? DEFAULT_ICONS[variant]);
</script>

<div
  class={["callout", pointer !== "none" && `pointer ${pointer}`, className]}
  style="{hueStyle(variant)}{style ?? ''}"
  role={variant === "danger" || variant === "warn" ? "alert" : "status"}
  {...rest}
>
  {#if iconName}<span class="icon"><Icon name={iconName} size={ICON_SIZE} /></span>{/if}
  <div class="content">
    {#if title}<p class="display title">{title}</p>{/if}
    {#if children}<div class="text">{@render children()}</div>{/if}
  </div>
</div>

<style>
  .callout {
    --tail: 18px;
    position: relative;
    display: flex;
    gap: var(--s-3);
    padding: var(--s-4) var(--s-5);
    border-radius: var(--r-lg);
    background: var(--c);
    color: var(--on-c);
    user-select: text;
  }

  .icon {
    display: grid;
    flex: none;
    margin-top: 2px;
  }

  .content {
    display: grid;
    gap: var(--s-1);
    min-width: 0;
  }

  .text {
    font-size: var(--fs-md);
    line-height: 1.4;
  }

  .pointer::after {
    content: "";
    position: absolute;
    width: var(--tail);
    height: var(--tail);
    background: var(--c);
    border-radius: 3px;
    transform: rotate(45deg);
  }

  .bottom-start::after,
  .bottom-center::after,
  .bottom-end::after {
    bottom: calc(var(--tail) / -2 + 1px);
  }

  .top-start::after,
  .top-center::after,
  .top-end::after {
    top: calc(var(--tail) / -2 + 1px);
  }

  .bottom-start::after,
  .top-start::after {
    left: var(--s-6);
  }

  .bottom-center::after,
  .top-center::after {
    left: calc(50% - var(--tail) / 2);
  }

  .bottom-end::after,
  .top-end::after {
    right: var(--s-6);
  }
</style>
