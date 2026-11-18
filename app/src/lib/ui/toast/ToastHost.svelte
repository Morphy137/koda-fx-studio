<script lang="ts">
  import { flip } from "svelte/animate";
  import { layer } from "../layer/layers";
  import { flyIn, tokenEasing, tokenMs } from "../motion";
  import ToastCard from "./ToastCard.svelte";
  import { toast, toastState } from "./toast.svelte";

  const ENTER_OFFSET_PX = 48;
</script>

<div
  class="host"
  role="region"
  aria-label={toastState.config.regionLabel || undefined}
  use:layer={{ kind: "toast", dismissOnOutside: false, dismissOnEscape: false }}
>
  {#each toastState.items as item (item.id)}
    <div
      class="slot"
      animate:flip={{ duration: tokenMs("--dur-3"), easing: tokenEasing("--ease-out") }}
      in:flyIn={{ x: ENTER_OFFSET_PX, y: 0 }}
      out:flyIn={{ x: ENTER_OFFSET_PX, y: 0 }}
    >
      <ToastCard {item} dismissLabel={toastState.config.dismissLabel} ondismiss={() => toast.dismiss(item.id)} />
    </div>
  {/each}
</div>

<style>
  .host {
    position: fixed;
    right: var(--s-5);
    bottom: var(--s-5);
    display: flex;
    flex-direction: column;
    gap: var(--s-3);
    width: min(380px, calc(100vw - var(--s-5) * 2));
    pointer-events: none;
  }

  .slot {
    pointer-events: auto;
  }
</style>
