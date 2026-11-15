<script lang="ts">
  import type { Snippet } from "svelte";
  import type { HTMLAttributes } from "svelte/elements";

  interface Props extends Omit<HTMLAttributes<HTMLElement>, "children"> {
    children: Snippet;
  }

  let { class: className, children, ...rest }: Props = $props();
</script>

<kbd class={["kbd", className]} {...rest}>{@render children()}</kbd>

<style>
  .kbd {
    display: inline-grid;
    place-items: center;
    min-width: 24px;
    height: 24px;
    padding: 0 var(--s-2);
    border-radius: var(--r-xs);
    background: var(--surface-2);
    color: var(--ink);
    box-shadow: 0 var(--lift-1) 0 var(--shadow-color);
    font-family: var(--font-mono);
    font-size: var(--fs-xs);
    font-weight: 600;
    line-height: 1;
  }
</style>
