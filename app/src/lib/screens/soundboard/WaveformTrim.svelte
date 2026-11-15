<script lang="ts">
  // The overview peaks of a sound with two handles over them that mark where it starts and stops.
  // Handles drag with the pointer and move with the arrow keys (Shift for bigger steps, Home and
  // End for the extremes). `onchange` fires when a gesture or key press finishes, with the values
  // already updated; `start` and `end` are milliseconds, `end` equals the duration when untrimmed.
  import { t } from "$lib/i18n/index.svelte";
  import { hueStyle, type Hue } from "$lib/ui";
  import { pointerDrag, type DragMove } from "$lib/ui/audio/actions";
  import { withMeterShape } from "$lib/ui/audio/meterShape";
  import { msToSeconds } from "./sound-visuals";

  interface Props {
    overview: number[];
    durationMs: number;
    start: number;
    end: number;
    /** Where the sound is playing, in milliseconds of the whole file; null when it is not. */
    playheadMs?: number | null;
    hue?: Hue;
    disabled?: boolean;
    label: string;
    onchange?: () => void;
  }

  /** Closest the two handles may get, so the trimmed sound never has no length. */
  const MIN_GAP_MS = 20;
  const STEP_MS = 50;
  const BIG_STEP_MS = 500;
  const BAR_GAP = 0.12;
  const MIN_BAR_HEIGHT = 2;
  const FULL_PERCENT = 100;

  let {
    overview,
    durationMs,
    start = $bindable(),
    end = $bindable(),
    playheadMs = null,
    hue = "accent",
    disabled = false,
    label,
    onchange,
  }: Props = $props();

  let lane: HTMLDivElement | undefined = $state();

  const bars = $derived(
    overview.map((peak, index) => {
      const height = Math.max(MIN_BAR_HEIGHT, Math.min(1, Math.max(0, peak)) * FULL_PERCENT);
      return { x: index + BAR_GAP, y: (FULL_PERCENT - height) / 2, height };
    }),
  );
  const barWidth = $derived(1 - BAR_GAP * 2);
  const startPercent = $derived((start / durationMs) * FULL_PERCENT);
  const endPercent = $derived((end / durationMs) * FULL_PERCENT);
  const playheadPercent = $derived(
    playheadMs === null ? null : Math.min(FULL_PERCENT, (playheadMs / durationMs) * FULL_PERCENT),
  );

  function clamp(value: number, low: number, high: number): number {
    return Math.min(high, Math.max(low, value));
  }

  function setStart(value: number) {
    start = Math.round(clamp(value, 0, end - MIN_GAP_MS));
  }

  function setEnd(value: number) {
    end = Math.round(clamp(value, start + MIN_GAP_MS, durationMs));
  }

  /** Milliseconds under a pointer x position. */
  function msAt(clientX: number): number {
    const rect = lane?.getBoundingClientRect();
    if (!rect || rect.width === 0) return 0;
    return ((clientX - rect.left) / rect.width) * durationMs;
  }

  function dragHandle(setter: (value: number) => void) {
    return {
      ondown: () => !disabled,
      onmove: (move: DragMove) => setter(msAt(move.x)),
      onend: (result: { moved: boolean }) => {
        if (result.moved) onchange?.();
      },
    };
  }

  function onkeydown(event: KeyboardEvent, current: number, setter: (value: number) => void, extremes: [number, number]) {
    const step = event.shiftKey ? BIG_STEP_MS : STEP_MS;
    let next: number;
    switch (event.key) {
      case "ArrowLeft":
      case "ArrowDown":
        next = current - step;
        break;
      case "ArrowRight":
      case "ArrowUp":
        next = current + step;
        break;
      case "PageDown":
        next = current - BIG_STEP_MS;
        break;
      case "PageUp":
        next = current + BIG_STEP_MS;
        break;
      case "Home":
        next = extremes[0];
        break;
      case "End":
        next = extremes[1];
        break;
      default:
        return;
    }
    event.preventDefault();
    const before = current;
    setter(next);
    if ((setter === setStart ? start : end) !== before) onchange?.();
  }

  const handleText = (ms: number) => t("soundboard.editor.handle_value", { value: msToSeconds(ms) });
</script>

<div class={["track", disabled && "disabled"]} style="{withMeterShape()}{hueStyle(hue)}">
  <div class="lane" bind:this={lane} role="group" aria-label={label}>
    {#snippet peaks(className: string)}
      <svg class={className} viewBox="0 0 {overview.length} {FULL_PERCENT}" preserveAspectRatio="none" aria-hidden="true">
        {#each bars as bar, index (index)}
          <rect x={bar.x} y={bar.y} width={barWidth} height={bar.height} />
        {/each}
      </svg>
    {/snippet}

    {@render peaks("peaks muted")}
    <div class="selected" style:clip-path="inset(0 {FULL_PERCENT - endPercent}% 0 {startPercent}%)">
      {@render peaks("peaks active")}
    </div>

    {#if playheadPercent !== null}
      <span class="playhead" style:left="{playheadPercent}%" aria-hidden="true"></span>
    {/if}

    <div
      class="handle start"
      role="slider"
      tabindex={disabled ? -1 : 0}
      aria-label={t("soundboard.editor.trim_start_handle")}
      aria-orientation="horizontal"
      aria-valuemin={0}
      aria-valuemax={Math.max(0, end - MIN_GAP_MS)}
      aria-valuenow={start}
      aria-valuetext={handleText(start)}
      aria-disabled={disabled}
      style:left="{startPercent}%"
      use:pointerDrag={dragHandle(setStart)}
      onkeydown={(event) => onkeydown(event, start, setStart, [0, end - MIN_GAP_MS])}
    >
      <span class="grip"></span>
    </div>
    <div
      class="handle end"
      role="slider"
      tabindex={disabled ? -1 : 0}
      aria-label={t("soundboard.editor.trim_end_handle")}
      aria-orientation="horizontal"
      aria-valuemin={start + MIN_GAP_MS}
      aria-valuemax={durationMs}
      aria-valuenow={end}
      aria-valuetext={handleText(end)}
      aria-disabled={disabled}
      style:left="{endPercent}%"
      use:pointerDrag={dragHandle(setEnd)}
      onkeydown={(event) => onkeydown(event, end, setEnd, [start + MIN_GAP_MS, durationMs])}
    >
      <span class="grip"></span>
    </div>
  </div>
</div>

<style>
  .track {
    padding: var(--meter-inset);
    border-radius: var(--meter-radius);
    background: var(--sunken);
  }

  .lane {
    position: relative;
    height: 96px;
    border-radius: calc(var(--meter-radius) - var(--meter-inset));
    touch-action: none;
  }

  .peaks,
  .selected {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    border-radius: inherit;
    overflow: hidden;
  }

  .selected {
    pointer-events: none;
  }

  .peaks.muted {
    fill: var(--on-sunken-soft);
    opacity: 0.45;
  }

  .peaks.active {
    fill: var(--c);
  }

  .playhead {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 2px;
    margin-left: -1px;
    background: var(--on-sunken);
    pointer-events: none;
  }

  .handle {
    position: absolute;
    top: 0;
    bottom: 0;
    z-index: 1;
    display: grid;
    place-items: center;
    width: 20px;
    margin-left: -10px;
    cursor: ew-resize;
    outline: none;
  }

  .disabled .handle {
    cursor: default;
  }

  .grip {
    width: 6px;
    height: 100%;
    border-radius: var(--r-pill);
    background: var(--c);
    box-shadow: 0 0 0 2px var(--sunken);
    transition: transform var(--dur-2) var(--ease-out);
  }

  .handle:hover .grip,
  .handle:focus-visible .grip {
    transform: scaleX(1.5);
  }

  .handle:focus-visible .grip {
    background: var(--on-sunken);
    box-shadow:
      0 0 0 2px var(--sunken),
      0 0 0 4px var(--c);
  }

  .disabled {
    opacity: 0.6;
  }
</style>
