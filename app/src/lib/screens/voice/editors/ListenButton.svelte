<script lang="ts">
  // The de-esser's "listen" switch, styled as a headphone key. While it is on, the output is the
  // sibilance band alone: the key turns red, pulses, and a warning says so.
  import { chain } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Badge, Button } from "$lib/ui";
  import { DEESSER } from "./param-ids";

  const descriptor = $derived(chain.descriptor(DEESSER.listen));
  const listening = $derived(chain.values[DEESSER.listen] === true);

  function toggle() {
    if (descriptor) chain.setParam(descriptor, !listening);
  }
</script>

{#if descriptor}
  <div class="listen">
    <span class={["pulse", listening && "on"]} aria-hidden="true"></span>
    <Button
      size="lg"
      variant={listening ? "solid" : "soft"}
      hue={listening ? "ink" : "red"}
      icon="headphones"
      aria-pressed={listening}
      onclick={toggle}
    >
      {t("voice.deesser.listen")}
    </Button>
    {#if listening}
      <Badge hue="danger" icon="warning" size="sm" role="status">{t("voice.deesser.listen_warning")}</Badge>
    {/if}
  </div>
{/if}

<style>
  .listen {
    position: relative;
    display: grid;
    justify-items: start;
    gap: var(--s-2);
  }

  .pulse {
    position: absolute;
    top: 0;
    left: 0;
    width: 100%;
    height: var(--ctl-lg);
    border-radius: var(--r-pill);
    box-shadow: 0 0 0 3px var(--danger);
    opacity: 0;
    pointer-events: none;
  }

  .on {
    animation: listen-pulse calc(var(--dur-loop) * 1.4) var(--ease-out) infinite;
  }

  @keyframes listen-pulse {
    from {
      opacity: 0.85;
      transform: scale(1);
    }
    to {
      opacity: 0;
      transform: scale(1.12, 1.5);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    :global(:root:not([data-motion="full"])) .on {
      animation: none;
      opacity: 0.6;
    }
  }

  :global(:root[data-motion="reduced"]) .on {
    animation: none;
    opacity: 0.6;
  }
</style>
