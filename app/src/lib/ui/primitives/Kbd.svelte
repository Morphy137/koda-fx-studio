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
    min-width: 28px;
    height: 28px;
    padding: 0 var(--s-2);
    border-radius: var(--r-xs);
    background: var(--sunken-2);
    color: var(--on-sunken);
    box-shadow:
      inset 0 0 0 1px color-mix(in oklab, var(--on-sunken) 16%, transparent),
      0 var(--lift-1) 0 var(--sunken);
    font-family: var(--font-mono);
    font-size: var(--fs-xs);
    font-weight: 700;
    letter-spacing: 0.02em;
    line-height: 1;
    white-space: nowrap;
  }

  @media (forced-colors: active) {
    .kbd {
      border: 1px solid ButtonText;
    }
  }
</style>
