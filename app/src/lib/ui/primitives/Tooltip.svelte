<script lang="ts">
  // Wrapper form of the `tooltip` action, for triggers that cannot take the action
  // directly. It listens for hover and focus bubbling up from the wrapped element.
  import type { Snippet } from "svelte";
  import type { Placement } from "../layer/position";
  import { tooltip } from "./tooltip-state.svelte";

  interface Props {
    text: string;
    placement?: Placement;
    delay?: number;
    disabled?: boolean;
    children: Snippet;
  }

  let { text, placement = "top", delay, disabled = false, children }: Props = $props();
</script>

<span class="anchor" use:tooltip={{ text, placement, delay, disabled }}>
  {@render children()}
</span>

<style>
  .anchor {
    display: inline-flex;
  }
</style>
