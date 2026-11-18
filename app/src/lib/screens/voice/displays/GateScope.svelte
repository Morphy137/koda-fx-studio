<script lang="ts">
  // The gate made visible: a horizontal level display with the live detector level, the
  // threshold as a marker you can drag (or press anywhere on the track), the hysteresis zone
  // below it where an open gate stays open, and the open/closed lamp.
  import { chain, engine, formatParamValue, numericValue } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { pointerDrag } from "$lib/ui/audio";
  import type { PointerDragOptions } from "$lib/ui/audio/actions";
  import Display from "./Display.svelte";
  import GateFloorMark from "./GateFloorMark.svelte";
  import GateLamp from "./GateLamp.svelte";
  import GateLevelFill from "./GateLevelFill.svelte";
  import { dbToPercent, gateMarks } from "./gate-scale";

  const THRESHOLD_ID = "gate.threshold_db";
  const HYSTERESIS_ID = "gate.hysteresis_db";
  const STEP_DB = 1;
  const FINE_STEP_DB = 0.1;
  const PAGE_STEP_DB = 5;
  const DECIMALS = 1;

  const descriptor = $derived(chain.descriptor(THRESHOLD_ID));
  const minDb = $derived(descriptor?.min ?? 0);
  const maxDb = $derived(descriptor?.max ?? 0);
  const stored = $derived(numericValue(chain.values[THRESHOLD_ID], numericValue(descriptor?.default, minDb)));
  /** The threshold under the user's hand, or null when nothing is being dragged. */
  let held = $state<number | null>(null);
  const threshold = $derived(held ?? stored);
  const hysteresis = $derived(numericValue(chain.values[HYSTERESIS_ID], 0));
  const learning = $derived(engine.meters?.gate.learning ?? false);
  const marks = $derived(gateMarks(minDb, maxDb));

  let track: HTMLDivElement | undefined = $state();
  let marker: HTMLDivElement | undefined = $state();

  function percent(db: number): number {
    return dbToPercent(db, minDb, maxDb);
  }

  function clampDb(db: number): number {
    return Number(Math.min(maxDb, Math.max(minDb, db)).toFixed(DECIMALS));
  }

  function send(db: number) {
    if (descriptor) chain.setParam(descriptor, clampDb(db));
  }

  function dbAt(clientX: number): number {
    const rect = track?.getBoundingClientRect();
    if (!rect || rect.width === 0) return stored;
    const fraction = Math.min(1, Math.max(0, (clientX - rect.left) / rect.width));
    return minDb + fraction * (maxDb - minDb);
  }

  function follow(clientX: number) {
    held = clampDb(dbAt(clientX));
    send(held);
  }

  const drag: PointerDragOptions = {
    ondown(event) {
      event.preventDefault();
      marker?.focus({ preventScroll: true });
      follow(event.clientX);
      return true;
    },
    onmove(move) {
      follow(move.x);
    },
    onend() {
      if (held !== null) send(held);
      held = null;
    },
  };

  function onKeyDown(event: KeyboardEvent) {
    let next: number | null = null;
    const step = event.shiftKey ? FINE_STEP_DB : STEP_DB;
    switch (event.key) {
      case "ArrowRight":
      case "ArrowUp":
        next = stored + step;
        break;
      case "ArrowLeft":
      case "ArrowDown":
        next = stored - step;
        break;
      case "PageUp":
        next = stored + PAGE_STEP_DB;
        break;
      case "PageDown":
        next = stored - PAGE_STEP_DB;
        break;
      case "Home":
        next = minDb;
        break;
      case "End":
        next = maxDb;
        break;
      default:
        return;
    }
    event.preventDefault();
    send(next);
  }

  function reset() {
    if (descriptor) chain.setParam(descriptor, descriptor.default);
  }
</script>

<Display caption={t("voice.gate.level")}>
  {#snippet aside()}<GateLamp />{/snippet}
  <div class="scope">
    <div class={["track", learning && "learning"]} bind:this={track} use:pointerDrag={drag}>
      <GateLevelFill {minDb} {maxDb} />
      <span
        class="zone"
        style:left="{percent(threshold - hysteresis)}%"
        style:width="{percent(threshold) - percent(threshold - hysteresis)}%"
        aria-hidden="true"
      ></span>
      <GateFloorMark {minDb} {maxDb} />
      <div
        bind:this={marker}
        class={["marker", held !== null && "dragging"]}
        style:left="{percent(threshold)}%"
        role="slider"
        tabindex="0"
        aria-label={t("audio.param.gate.threshold_db")}
        aria-orientation="horizontal"
        aria-valuemin={minDb}
        aria-valuemax={maxDb}
        aria-valuenow={threshold}
        aria-valuetext={descriptor ? formatParamValue(descriptor, threshold) : undefined}
        onkeydown={onKeyDown}
        ondblclick={reset}
      >
        <span class="grip"></span>
      </div>
    </div>
    <div class="marks" aria-hidden="true">
      {#each marks as mark (mark)}
        <span class="mark mono" style:left="{percent(mark)}%">{mark}</span>
      {/each}
    </div>
  </div>
</Display>

<style>
  .scope {
    display: grid;
    gap: var(--s-1);
    padding-block: var(--s-1);
  }

  .track {
    position: relative;
    height: 64px;
    border-radius: var(--r-md);
    background: var(--sunken-2);
    overflow: hidden;
    cursor: ew-resize;
    touch-action: none;
  }

  /* While the gate listens to the room, a soft band sweeps along the track. */
  .learning::before {
    content: "";
    position: absolute;
    inset: 0;
    z-index: 1;
    background: linear-gradient(90deg, transparent, color-mix(in srgb, var(--c) 45%, transparent), transparent);
    background-size: 40% 100%;
    background-repeat: no-repeat;
    animation: gate-listen calc(var(--dur-loop) * 2) var(--ease-in-out) infinite alternate;
    pointer-events: none;
  }

  @keyframes gate-listen {
    from {
      background-position: -20% 0;
    }
    to {
      background-position: 120% 0;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    :global(:root:not([data-motion="full"])) .learning::before {
      animation: none;
      background-position: 50% 0;
    }
  }

  :global(:root[data-motion="reduced"]) .learning::before {
    animation: none;
    background-position: 50% 0;
  }

  /* Between the close and the open threshold: an open gate stays open down to here. */
  .zone {
    position: absolute;
    top: 0;
    bottom: 0;
    background-image: repeating-linear-gradient(
      135deg,
      transparent 0 5px,
      color-mix(in srgb, var(--on-sunken) 22%, transparent) 5px 8px
    );
    border-left: 2px dotted color-mix(in srgb, var(--on-sunken) 55%, transparent);
    transition:
      left var(--dur-4) var(--ease-out),
      width var(--dur-4) var(--ease-out);
    pointer-events: none;
  }

  .marker {
    position: absolute;
    top: 0;
    bottom: 0;
    z-index: 2;
    width: 28px;
    margin-left: -14px;
    display: grid;
    place-items: center;
    cursor: grab;
    outline: none;
    transition: left var(--dur-4) var(--ease-out);
  }

  .marker.dragging {
    cursor: grabbing;
    transition: none;
  }

  .grip {
    position: relative;
    width: 6px;
    height: 100%;
    border-radius: var(--r-pill);
    background: var(--thumb);
    box-shadow: 0 0 0 2px var(--sunken-2);
    transition: width var(--dur-2) var(--ease-spring);
  }

  .grip::after {
    content: "";
    position: absolute;
    top: 50%;
    left: 50%;
    width: 18px;
    height: 30px;
    border-radius: var(--r-pill);
    background: var(--thumb);
    box-shadow: 0 var(--lift-1) 0 var(--thumb-deep);
    transform: translate(-50%, -50%);
  }

  .marker:hover .grip,
  .dragging .grip {
    width: 8px;
  }

  .marker:focus-visible .grip::after {
    box-shadow:
      0 var(--lift-1) 0 var(--thumb-deep),
      var(--focus-ring);
  }

  .marks {
    position: relative;
    height: 14px;
    font-size: var(--fs-xs);
    color: var(--on-sunken-soft);
  }

  .mark {
    position: absolute;
    transform: translateX(-50%);
  }

  .mark:first-child {
    transform: none;
  }

  .mark:last-child {
    transform: translateX(-100%);
  }
</style>
