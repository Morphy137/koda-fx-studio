<script lang="ts">
  // Shared frame of every screen: a big title, an optional subtitle, the body and the buttons.
  import type { Snippet } from "svelte";

  interface Props {
    title: string;
    subtitle?: string;
    children?: Snippet;
    actions?: Snippet;
  }

  let { title, subtitle, children, actions }: Props = $props();
</script>

<section class="layout">
  <div class="head">
    <h1 class="display-lg">{title}</h1>
    {#if subtitle}<p class="subtitle">{subtitle}</p>{/if}
  </div>
  <div class="main">{@render children?.()}</div>
  {#if actions}<footer class="actions">{@render actions()}</footer>{/if}
</section>

<style>
  .layout {
    display: grid;
    grid-template-rows: auto 1fr auto;
    gap: var(--s-4);
    height: 100%;
  }

  h1 {
    margin: 0;
  }

  .subtitle {
    margin: var(--s-2) 0 0;
    color: var(--ink-soft);
    font-size: var(--fs-lg);
    line-height: 1.45;
    user-select: text;
  }

  .main {
    min-height: 0;
    display: grid;
    align-content: start;
    gap: var(--s-4);
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    align-items: center;
    gap: var(--s-3);
    padding-top: var(--s-2);
  }
</style>
