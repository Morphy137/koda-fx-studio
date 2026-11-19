<script lang="ts">
  import type { HTMLAttributes } from "svelte/elements";
  import { hueStyle, type Hue } from "../hue";

  interface Props extends Omit<HTMLAttributes<HTMLDivElement>, "children" | "onchange" | "oninput"> {
    value?: number;
    min?: number;
    max?: number;
    step?: number;
    /** Restored on double-click. */
    defaultValue?: number;
    hue?: Hue;
    disabled?: boolean;
    /** Tick marks: a number of equal divisions (marks = n + 1) or explicit values. */
    ticks?: number | number[];
    /** Value bubble above the thumb: while interacting, always, or never. */
    bubble?: "active" | "always" | "never";
    /** Formats the bubble text and aria-valuetext. */
    format?: (value: number) => string;
    /** Wheel adjusts while the slider has focus ("focus") or whenever hovered ("hover"). */
    wheel?: "focus" | "hover" | "off";
    /** Fires on every change while dragging. */
    oninput?: (value: number) => void;
    /** Fires once an interaction is committed (pointer release, key press, wheel, reset). */
    onchange?: (value: number) => void;
    "aria-label"?: string;
    "aria-labelledby"?: string;
  }

  const FINE_DIVISOR = 10;
  const COARSE_FRACTION = 10;
  /** Half the thumb width: the rail extends this far past the value range at both ends. */
  const THUMB_INSET_PX = 14;

  let {
    value = $bindable(0),
    min = 0,
    max = 100,
    step = 1,
    defaultValue,
    hue = "accent",
    disabled = false,
    ticks,
    bubble = "active",
    format = (v: number) => String(v),
    wheel = "focus",
    oninput,
    onchange,
    class: className,
    style,
    "aria-label": ariaLabel,
    "aria-labelledby": ariaLabelledby,
    ...rest
  }: Props = $props();

  let rail: HTMLDivElement | undefined = $state();
  let thumb: HTMLDivElement | undefined = $state();
  let dragging = $state(false);

  const span = $derived(max - min);
  const fraction = $derived(span === 0 ? 0 : (Math.min(max, Math.max(min, value)) - min) / span);
  const tickFractions = $derived.by(() => {
    if (ticks === undefined || span === 0) return [];
    const values = Array.isArray(ticks)
      ? ticks
      : Array.from({ length: ticks + 1 }, (_, index) => min + (span * index) / ticks);
    return values.map((tick) => (tick - min) / span);
  });

  function decimalsOf(number: number): number {
    const [, fractionPart = ""] = String(number).split(".");
    return fractionPart.length;
  }

  function clean(raw: number, decimals: number): number {
    return Math.min(max, Math.max(min, Number(raw.toFixed(decimals))));
  }

  function snap(raw: number): number {
    return clean(min + Math.round((raw - min) / step) * step, decimalsOf(step));
  }

  function commit(next: number, final: boolean) {
    if (next !== value) {
      value = next;
      oninput?.(next);
    }
    if (final) onchange?.(next);
  }

  function valueAt(clientX: number): number {
    const rect = rail!.getBoundingClientRect();
    const usable = Math.max(1, rect.width - THUMB_INSET_PX * 2);
    const ratio = Math.min(1, Math.max(0, (clientX - rect.left - THUMB_INSET_PX) / usable));
    return snap(min + ratio * span);
  }

  function onpointerdown(event: PointerEvent) {
    if (disabled || event.button !== 0 || !rail) return;
    event.preventDefault();
    rail.setPointerCapture(event.pointerId);
    dragging = true;
    thumb?.focus({ preventScroll: true });
    commit(valueAt(event.clientX), false);
  }

  function onpointermove(event: PointerEvent) {
    if (dragging) commit(valueAt(event.clientX), false);
  }

  function endDrag(event: PointerEvent) {
    if (!dragging) return;
    dragging = false;
    if (rail?.hasPointerCapture(event.pointerId)) rail.releasePointerCapture(event.pointerId);
    onchange?.(value);
  }

  function reset() {
    if (disabled || defaultValue === undefined) return;
    commit(snap(defaultValue), true);
  }

  function nudge(direction: 1 | -1, fine: boolean) {
    const unit = fine ? step / FINE_DIVISOR : step;
    commit(clean(value + direction * unit, decimalsOf(step) + (fine ? 1 : 0)), true);
  }

  function onkeydown(event: KeyboardEvent) {
    if (disabled) return;
    const coarse = Math.max(step, Math.round(span / COARSE_FRACTION / step) * step);
    let next: number | null = null;
    switch (event.key) {
      case "ArrowRight":
      case "ArrowUp":
        nudge(1, event.shiftKey);
        break;
      case "ArrowLeft":
      case "ArrowDown":
        nudge(-1, event.shiftKey);
        break;
      case "PageUp":
        next = clean(value + coarse, decimalsOf(step));
        break;
      case "PageDown":
        next = clean(value - coarse, decimalsOf(step));
        break;
      case "Home":
        next = min;
        break;
      case "End":
        next = max;
        break;
      default:
        return;
    }
    event.preventDefault();
    if (next !== null) commit(next, true);
  }

  /** A non-passive wheel listener (Svelte's `onwheel` is passive and cannot prevent scrolling). */
  function wheelStep(node: HTMLElement) {
    const handler = (event: WheelEvent) => {
      if (disabled || wheel === "off" || event.deltaY === 0) return;
      if (wheel === "focus" && document.activeElement !== thumb) return;
      event.preventDefault();
      nudge(event.deltaY < 0 ? 1 : -1, event.shiftKey);
    };
    node.addEventListener("wheel", handler, { passive: false });
    return { destroy: () => node.removeEventListener("wheel", handler) };
  }
</script>

<div
  class={["slider", disabled && "disabled", dragging && "dragging", className]}
  style="{hueStyle(hue)}--p: {fraction}; --inset: {THUMB_INSET_PX}px;{style ?? ''}"
  use:wheelStep
  {...rest}
>
  <div
    class={["rail", disabled && "hatched"]}
    role="presentation"
    bind:this={rail}
    {onpointerdown}
    {onpointermove}
    onpointerup={endDrag}
    onpointercancel={endDrag}
    ondblclick={reset}
  >
    <div class="fill"></div>
    {#each tickFractions as tick}
      <span class="tick" style:left="calc(var(--inset) + (100% - var(--inset) * 2) * {tick})"></span>
    {/each}
    <div
      class="thumb"
      role="slider"
      tabindex={disabled ? -1 : 0}
      aria-valuemin={min}
      aria-valuemax={max}
      aria-valuenow={value}
      aria-valuetext={format(value)}
      aria-orientation="horizontal"
      aria-label={ariaLabel}
      aria-labelledby={ariaLabelledby}
      aria-disabled={disabled || undefined}
      bind:this={thumb}
      {onkeydown}
    >
      <span class="grip"></span>
    </div>
    {#if bubble !== "never"}
      <span class={["bubble", bubble === "always" && "always"]} aria-hidden="true">{format(value)}</span>
    {/if}
  </div>
</div>

<style>
  .slider {
    position: relative;
    display: flex;
    align-items: center;
    height: var(--ctl-md);
    min-width: 96px;
    touch-action: none;
  }

  .rail {
    position: relative;
    width: 100%;
    height: 10px;
    border-radius: var(--r-pill);
    background: var(--track);
    cursor: pointer;
  }

  .rail.hatched {
    cursor: not-allowed;
  }

  /* The pointer target is the full control height, not just the 10 px rail. */
  .rail::before {
    content: "";
    position: absolute;
    inset: -15px 0;
  }

  .fill {
    position: absolute;
    inset: 0 auto 0 0;
    width: calc(var(--inset) + (100% - var(--inset) * 2) * var(--p));
    border-radius: var(--r-pill);
    background: var(--c);
  }

  .tick {
    position: absolute;
    top: 18px;
    width: 3px;
    height: 7px;
    margin-left: -1.5px;
    border-radius: var(--r-pill);
    background: var(--ink-faint);
  }

  .thumb {
    position: absolute;
    top: 50%;
    left: calc(var(--inset) + (100% - var(--inset) * 2) * var(--p));
    display: grid;
    place-items: center;
    width: var(--thumb-size);
    height: var(--thumb-size);
    /* Keep the thumb face centred vertically on the rail across rest, hover, and drag states. */
    margin: calc(var(--thumb-size) / -2) 0 0 calc(var(--thumb-size) / -2);
    --thumb-size: 28px;
    border-radius: var(--r-sm);
    background: var(--thumb);
    box-shadow: 0 var(--lift-2) 0 var(--thumb-deep);
    cursor: grab;
    transition:
      transform var(--dur-3) var(--ease-spring),
      box-shadow var(--dur-3) var(--ease-spring);
  }

  .thumb:focus-visible {
    box-shadow:
      var(--focus-ring),
      0 var(--lift-2) 0 var(--thumb-deep);
  }

  .slider:not(.disabled) .thumb:hover {
    transform: scale(1.04);
  }

  .slider.dragging .thumb {
    cursor: grabbing;
    transform: scale(1.08);
    box-shadow: 0 var(--lift-1) 0 var(--thumb-deep);
    transition-duration: var(--dur-1);
  }

  .slider.dragging .thumb:focus-visible {
    box-shadow:
      var(--focus-ring),
      0 var(--lift-1) 0 var(--thumb-deep);
  }

  .grip {
    width: 12px;
    height: 4px;
    border-radius: var(--r-pill);
    background: var(--c);
  }

  .disabled .thumb {
    background: var(--thumb-deep);
    box-shadow: none;
    cursor: not-allowed;
  }

  .disabled .grip {
    background: var(--ink-faint);
  }

  .bubble {
    position: absolute;
    bottom: calc(100% + var(--s-4));
    left: calc(var(--p) * 100%);
    padding: 3px var(--s-2);
    border-radius: var(--r-xs);
    background: var(--sunken);
    color: var(--on-sunken);
    font-family: var(--font-mono);
    font-size: var(--fs-xs);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
    pointer-events: none;
    opacity: 0;
    /* Keep horizontal edge clamping synchronous with --p while springing only vertical reveal. */
    transform: translateX(calc(var(--p) * -100%));
    translate: 0 4px;
    transition:
      opacity var(--dur-2) var(--ease-out),
      translate var(--dur-3) var(--ease-spring);
  }

  .bubble.always,
  .slider:not(.disabled):hover .bubble,
  .dragging .bubble,
  .slider:has(.thumb:focus-visible) .bubble {
    opacity: 1;
    translate: 0 0;
  }
</style>
