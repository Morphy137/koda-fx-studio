<script lang="ts">
  // The microphone input gauge: the live input peak against the sweet spot where a voice should
  // sit, with the microphone's hardware mute overlaid on the dial.
  import type { HTMLAttributes } from "svelte/elements";
  import { Gauge } from "$lib/ui/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Badge } from "$lib/ui";
  import { engine } from "../engine.svelte";

  interface Props extends Omit<HTMLAttributes<HTMLDivElement>, "children"> {
    /** Width of the dial in pixels. */
    size?: number;
  }

  const MIN_DB = -60;
  const MAX_DB = 0;
  /** Where speech peaks should land on a close-miked voice, in dBFS. */
  const SWEET_SPOT_DB: [number, number] = [-24, -12];
  const WARN_DB = -12;
  const DANGER_DB = -3;
  const DEFAULT_SIZE = 220;

  let { size = DEFAULT_SIZE, class: className, style, ...rest }: Props = $props();

  const formatDb = (db: number) => (db <= MIN_DB ? "−∞" : db.toFixed(0));
</script>

<div class={["mic-gauge", className]} style="--size: {size}px; {style ?? ''}" {...rest}>
  <Gauge
    value={engine.inputPeakDb}
    min={MIN_DB}
    max={MAX_DB}
    warnAt={WARN_DB}
    dangerAt={DANGER_DB}
    sweetSpot={SWEET_SPOT_DB}
    format={formatDb}
    ariaLabel={t("device.gauge_label")}
  />
  {#if engine.hardwareMutedStable}
    <div class="overlay">
      <Badge hue="warn" icon="microphone-off">{t("titlebar.hardware_muted")}</Badge>
    </div>
  {/if}
</div>

<style>
  .mic-gauge {
    position: relative;
    width: var(--size);
  }

  .overlay {
    position: absolute;
    inset: auto 0 22%;
    display: flex;
    justify-content: center;
    animation: overlay-in var(--dur-3) var(--ease-spring);
  }

  @keyframes overlay-in {
    from {
      opacity: 0;
      transform: translateY(8px) scale(0.9);
    }
  }
</style>
