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
    subtitle?: string;
    icon?: IconName;
    hue?: Hue;
    muted?: boolean;
    fill?: boolean;
    headingLevel?: 2 | 3;
    badge?: Snippet;
    actions?: Snippet;
    footer?: Snippet;
    children: Snippet;
  }

  const ICON_SIZE = 24;

  let {
    title,
    subtitle,
    icon,
    hue = "accent",
    muted = false,
    fill = false,
    headingLevel = 3,
    badge,
    actions,
    footer,
    children,
    class: className,
    style,
    ...rest
  }: Props = $props();

  const generatedId = $props.id();
  const titleId = `${generatedId}-title`;
</script>

<section
  class={["module-panel", fill && "fill", className]}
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
    {#if subtitle}
      <span class="subtitle">{subtitle}</span>
    {/if}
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

  {#if footer}
    <footer class="footer">
      {@render footer()}
    </footer>
  {/if}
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

  .module-panel.fill {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
  }

  .band {
    display: flex;
    flex: none;
    align-items: center;
    gap: var(--s-3);
    min-height: 56px;
    padding: var(--s-3) var(--s-4);
    background: var(--c);
    color: var(--on-c);
  }

  .band > :global(:not(.title, .subtitle)) {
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
    /* Leave headroom for uppercase accents so overflow: hidden does not clip them. */
    padding-top: 0.3em;
    margin-top: -0.3em;
    overflow: hidden;
    font-size: var(--fs-lg);
    line-height: 1;
    text-box: trim-both cap alphabetic;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  h2.title {
    font-size: var(--fs-xl);
  }

  .subtitle {
    flex: 0 1 auto;
    min-inline-size: 0;
    padding-top: 0.3em;
    margin-top: -0.3em;
    overflow: hidden;
    font-size: var(--fs-sm);
    font-weight: 600;
    line-height: 1;
    text-box: trim-both cap alphabetic;
    text-overflow: ellipsis;
    white-space: nowrap;
    opacity: 0.86;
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
    align-content: start;
    gap: var(--s-4);
    padding: var(--s-4) var(--s-5);
    transition:
      opacity var(--dur-3) var(--ease-out),
      filter var(--dur-3) var(--ease-out);
  }

  .fill .body {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    overscroll-behavior: contain;
  }

  /* Reflects a bypassed module or master FX without blocking parameter inspection/editing. */
  .body.muted {
    opacity: 0.58;
    filter: saturate(0.45);
  }

  .footer {
    display: flex;
    flex: none;
    align-items: center;
    gap: var(--s-2);
    padding: var(--s-3) var(--s-4);
    border-top: 1px solid var(--line);
  }
</style>
