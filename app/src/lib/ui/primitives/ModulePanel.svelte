<script lang="ts">
  // Banded editor card shared by Effects and Voice modules: a solid-hue header band with an icon,
  // truncated uppercase display title, optional status badge and right-aligned action controls, over
  // a neutral surface body that dims smoothly when muted without blocking parameter inspection.
  import type { Snippet } from "svelte";
  import type { HTMLAttributes } from "svelte/elements";
  import { hueStyle, type Hue } from "../hue";
  import Icon from "../icons/Icon.svelte";
  import type { IconName } from "../icons/shapes";

  interface Props extends Omit<HTMLAttributes<HTMLElement>, "children"> {
    title: string;
    icon?: IconName;
    hue?: Hue;
    muted?: boolean;
    headingLevel?: 2 | 3;
    badge?: Snippet;
    actions?: Snippet;
    children: Snippet;
  }

  const ICON_SIZE = 24;

  let {
    title,
    icon,
    hue = "accent",
    muted = false,
    headingLevel = 3,
    badge,
    actions,
    children,
    class: className,
    style,
    ...rest
  }: Props = $props();

  const generatedId = $props.id();
  const titleId = `${generatedId}-title`;
</script>

<section
  class={["module-panel", className]}
  style="{hueStyle(hue)}{style ?? ''}"
  aria-labelledby={rest["aria-labelledby"] ?? titleId}
  {...rest}
>
  <header class="band">
    {#if icon}
      <span class="mark" aria-hidden="true">
        <Icon name={icon} size={ICON_SIZE} />
      </span>
    {/if}
    <svelte:element this={headingLevel === 2 ? "h2" : "h3"} id={titleId} class="title display">
      {title}
    </svelte:element>
    {@render badge?.()}
    {#if actions}
      <div class="actions">
        {@render actions()}
      </div>
    {/if}
  </header>

  <div class={["body", muted && "muted"]}>
    {@render children()}
  </div>
</section>

<style>
  .module-panel {
    min-width: 0;
    border-radius: var(--r-xl);
    background: var(--nested-fill, var(--surface));
    color: var(--ink);
    box-shadow: 0 var(--lift-2) 0 var(--c-deep);
    overflow: hidden;
  }

  .band {
    display: flex;
    align-items: center;
    gap: var(--s-3);
    min-height: 56px;
    padding: var(--s-3) var(--s-4);
    background: var(--c);
    color: var(--on-c);
  }

  .band > :global(:not(.title)) {
    flex-shrink: 0;
  }

  .mark {
    display: grid;
    flex: none;
    place-items: center;
  }

  .title {
    flex: 0 1 auto;
    min-inline-size: 0;
    padding-top: 0.15em;
    overflow: hidden;
    font-size: var(--fs-lg);
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  h2.title {
    font-size: var(--fs-xl);
  }

  .actions {
    display: flex;
    align-items: center;
    gap: var(--s-2);
    flex: none;
    margin-inline-start: auto;
  }

  .body {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--s-4);
    padding: var(--s-4) var(--s-5);
    transition:
      opacity var(--dur-3) var(--ease-out),
      filter var(--dur-3) var(--ease-out);
  }

  /* Reflects a bypassed module or master FX without blocking parameter inspection/editing. */
  .body.muted {
    opacity: 0.58;
    filter: saturate(0.45);
  }
</style>
