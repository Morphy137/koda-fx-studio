<script lang="ts">
  // The big friendly block at the top of a wizard screen: a tilted badge with an icon, a title,
  // a line of text and the screen's actions.
  import type { Snippet } from "svelte";
  import { Icon, hueStyle, type Hue, type IconName } from "$lib/ui";

  interface Props {
    icon: IconName;
    hue: Hue;
    title: string;
    body?: string;
    /** Gently pulses the badge (waiting for something). */
    pulse?: boolean;
    children?: Snippet;
  }

  let { icon, hue, title, body, pulse = false, children }: Props = $props();
</script>

<section class="hero" style={hueStyle(hue)}>
  <span class={["badge", pulse && "pulse"]} aria-hidden="true"><Icon name={icon} size={34} /></span>
  <div class="text">
    <h3 class="display title">{title}</h3>
    {#if body}<p class="lead">{body}</p>{/if}
    {#if children}<div class="actions">{@render children()}</div>{/if}
  </div>
</section>

<style>
  .hero {
    display: flex;
    align-items: flex-start;
    gap: var(--s-5);
  }

  .badge {
    display: grid;
    flex: none;
    place-items: center;
    width: 76px;
    height: 76px;
    border-radius: var(--r-xl);
    background: var(--c);
    color: var(--on-c);
    box-shadow: 0 var(--lift-3) 0 var(--c-deep);
    transform: rotate(-5deg);
  }

  .pulse {
    animation: pulse 1.6s var(--ease-in-out) infinite;
  }

  @keyframes pulse {
    50% {
      transform: rotate(-5deg) scale(1.07);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .pulse {
      animation: none;
    }
  }

  .text {
    display: grid;
    gap: var(--s-2);
    min-width: 0;
  }

  .title {
    font-size: var(--fs-2xl);
    line-height: 1.1;
  }

  .lead {
    color: var(--ink-soft);
    max-width: 60ch;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-2);
    margin-top: var(--s-2);
  }

  @media (max-width: 560px) {
    .hero {
      flex-direction: column;
    }

    .badge {
      width: 56px;
      height: 56px;
    }
  }
</style>
