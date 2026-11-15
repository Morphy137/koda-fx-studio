<script lang="ts">
  import type { HTMLAttributes } from "svelte/elements";
  import { arcPath } from "./arc";
  import { withHue, type Hue } from "./hue";
  import ReadoutField from "./ReadoutField.svelte";
  import {
    arcSpan,
    clamp,
    defaultFormat,
    normToValue,
    parseNumber,
    snapToStep,
    valueToNorm,
    resolveScale,
    type Scale,
  } from "./scales";
  import { valueControl } from "./valueControl";

  interface Props
    extends Omit<HTMLAttributes<HTMLDivElement>, "oninput" | "onchange" | "children"> {
    value?: number;
    min?: number;
    max?: number;
    /** Snap resolution in value units; 0 = continuous. Only applied to linear scales. */
    step?: number;
    /** Value restored by double-click / Alt-click. Defaults to the origin (bipolar) or min. */
    defaultValue?: number;
    scale?: Scale;
    /** The arc grows from `origin` instead of from the minimum (gains, pans). */
    bipolar?: boolean;
    /** Value at which a bipolar arc starts. Defaults to the middle of the range. */
    origin?: number;
    size?: "sm" | "md" | "lg";
    hue?: Hue;
    disabled?: boolean;
    /** Text shown under the knob. */
    label?: string;
    /** Accessible name; falls back to `label`. */
    ariaLabel?: string;
    /** Accessible name of the readout's "type a value" button. */
    editLabel?: string;
    /** Readout text. Digits only by default. */
    format?: (value: number) => string;
    /** Converts typed text to a value; return null to reject. */
    parse?: (text: string) => number | null;
    /** Small outer arc between two values (for example gain reduction around a threshold). */
    meter?: { from: number; to: number } | null;
    showReadout?: boolean;
    /** Whether the mouse wheel adjusts the value while hovered. */
    wheel?: boolean;
    oninput?: (value: number) => void;
    onchange?: (value: number) => void;
    ongesturestart?: () => void;
    ongestureend?: () => void;
  }

  let {
    value = $bindable(0),
    min = 0,
    max = 1,
    step = 0,
    defaultValue,
    scale = "linear",
    bipolar = false,
    origin,
    size = "md",
    hue = "accent",
    disabled = false,
    label,
    ariaLabel,
    editLabel,
    format,
    parse = parseNumber,
    meter = null,
    showReadout = true,
    wheel = true,
    oninput,
    onchange,
    ongesturestart,
    ongestureend,
    class: className,
    style,
    ...rest
  }: Props = $props();

  /** Knob travel: a 270 degree sweep centred on 12 o'clock. */
  const SWEEP_DEG = 270;
  const ARC_CENTER = 50;
  const TRACK_RADIUS = 42;
  const METER_RADIUS = 33;
  const PATH_LENGTH = 100;
  /** Pixels of drag travel (`dx - dy`) that sweep the full range. */
  const DRAG_PIXELS = 200;
  /** Keyboard / wheel step as a fraction of the range when no `step` applies. */
  const DEFAULT_STEP_NORM = 0.01;
  /** Arcs shorter than this (in path units) are hidden instead of drawn as a dot. */
  const MIN_VISIBLE_ARC = 0.3;
  /** Angle of the pointer line at the minimum. */
  const POINTER_START_DEG = -SWEEP_DEG / 2;

  const trackPath = arcPath(ARC_CENTER, ARC_CENTER, TRACK_RADIUS, -SWEEP_DEG / 2, SWEEP_DEG / 2);
  const meterPath = arcPath(ARC_CENTER, ARC_CENTER, METER_RADIUS, -SWEEP_DEG / 2, SWEEP_DEG / 2);

  const spec = $derived({ min, max, scale: bipolar ? ("linear" as const) : scale });
  const norm = $derived(valueToNorm(value, spec));
  const originValue = $derived(origin ?? (min + max) / 2);
  const originNorm = $derived(bipolar ? valueToNorm(originValue, spec) : 0);
  const resetValue = $derived(defaultValue ?? (bipolar ? originValue : min));
  const stepNorm = $derived(
    step > 0 && resolveScale(spec) === "linear" && max !== min
      ? Math.abs(step / (max - min))
      : DEFAULT_STEP_NORM,
  );

  const valueArc = $derived.by(() => {
    const { from, to } = arcSpan(norm, originNorm);
    return { start: from * PATH_LENGTH, length: (to - from) * PATH_LENGTH };
  });
  const meterArc = $derived.by(() => {
    if (!meter) return null;
    const a = valueToNorm(meter.from, spec);
    const b = valueToNorm(meter.to, spec);
    const { from, to } = arcSpan(b, a);
    return { start: from * PATH_LENGTH, length: (to - from) * PATH_LENGTH };
  });

  const pointerAngle = $derived(POINTER_START_DEG + SWEEP_DEG * norm);
  const text = $derived(format ? format(value) : defaultFormat(value, spec, step));
  const name = $derived(ariaLabel ?? label);

  let adjusting = $state(false);

  function setValue(next: number): boolean {
    const bounded = clamp(next, Math.min(min, max), Math.max(min, max));
    if (bounded === value) return false;
    value = bounded;
    oninput?.(bounded);
    return true;
  }

  function setNorm(nextNorm: number): boolean {
    let next = normToValue(nextNorm, spec);
    if (step > 0 && resolveScale(spec) === "linear") next = snapToStep(next, step, min);
    return setValue(next);
  }

  function commitTyped(textValue: string) {
    const parsed = parse(textValue);
    if (parsed === null) return;
    ongesturestart?.();
    if (setValue(parsed)) onchange?.(value);
    ongestureend?.();
  }
</script>

<div
  class={["knob", `size-${size}`, className]}
  class:active={adjusting}
  class:disabled
  style={withHue(hue, style)}
  {...rest}
>
  <div
    class="dial"
    role="slider"
    tabindex={disabled ? -1 : 0}
    aria-label={name}
    aria-valuemin={min}
    aria-valuemax={max}
    aria-valuenow={value}
    aria-valuetext={text}
    aria-disabled={disabled || undefined}
    aria-orientation="vertical"
    use:valueControl={{
      axis: "both",
      lockPointer: true,
      disabled,
      wheel,
      norm,
      stepNorm,
      pixelsFullRange: () => DRAG_PIXELS,
      set: (nextNorm) => setNorm(nextNorm),
      reset: () => setValue(resetValue),
      commit: () => onchange?.(value),
      gestureStart: () => {
        adjusting = true;
        ongesturestart?.();
      },
      gestureEnd: () => {
        adjusting = false;
        ongestureend?.();
      },
    }}
  >
    <svg viewBox="0 0 100 100" aria-hidden="true" focusable="false">
      <path class="track" d={trackPath} pathLength={PATH_LENGTH} />
      {#if meterArc}
        <path
          class="meter"
          d={meterPath}
          pathLength={PATH_LENGTH}
          style:stroke-dasharray="{meterArc.length} {PATH_LENGTH * 3}"
          style:stroke-dashoffset={-meterArc.start}
          style:opacity={meterArc.length < MIN_VISIBLE_ARC ? 0 : 1}
        />
      {/if}
      <path
        class="value"
        d={trackPath}
        pathLength={PATH_LENGTH}
        style:stroke-dasharray="{valueArc.length} {PATH_LENGTH * 3}"
        style:stroke-dashoffset={-valueArc.start}
        style:opacity={valueArc.length < MIN_VISIBLE_ARC ? 0 : 1}
      />
      <g class="cap-group">
        <circle class="cap-shadow" cx="50" cy="53.5" r="28" />
        <circle class="cap" cx="50" cy="50" r="28" />
        <g class="pointer" style:transform="rotate({pointerAngle}deg)">
          <line x1="50" y1="40" x2="50" y2="28" />
        </g>
      </g>
    </svg>
  </div>

  {#if label}
    <span class="label">{label}</span>
  {/if}
  {#if showReadout}
    <ReadoutField {text} active={adjusting} {disabled} {editLabel} oncommit={commitTyped} />
  {/if}
</div>

<style>
  .knob {
    --dial: 56px;
    display: inline-flex;
    flex-direction: column;
    align-items: center;
    gap: var(--s-1);
    color: var(--ink);
    font-family: var(--font-body);
    user-select: none;
    -webkit-user-select: none;
  }
  .size-sm {
    --dial: 40px;
  }
  .size-lg {
    --dial: 84px;
  }

  .dial {
    width: var(--dial);
    height: var(--dial);
    border-radius: 50%;
    touch-action: none;
    /* Grab communicates free 2D drag on a rotary control; active drag locks/hides the cursor. */
    cursor: grab;
    outline: none;
    transition: transform var(--dur-2) var(--ease-spring);
  }
  .dial:focus-visible {
    box-shadow: var(--focus-ring);
  }
  .active .dial {
    transform: scale(1.06);
    cursor: grabbing;
  }

  svg {
    display: block;
    width: 100%;
    height: 100%;
    overflow: visible;
  }

  path {
    fill: none;
    stroke-linecap: round;
  }
  .track {
    stroke: var(--track);
    stroke-width: 10;
  }
  .value {
    stroke: var(--h);
    stroke-width: 6;
    transition:
      stroke-dasharray var(--dur-3) var(--ease-out),
      stroke-dashoffset var(--dur-3) var(--ease-out),
      opacity var(--dur-2) var(--ease-out);
  }
  .meter {
    stroke: var(--ink);
    stroke-width: 3.5;
    transition:
      stroke-dasharray var(--dur-1) linear,
      stroke-dashoffset var(--dur-1) linear,
      opacity var(--dur-2) var(--ease-out);
  }

  .cap-shadow {
    fill: var(--h-deep);
  }
  .cap {
    fill: var(--h);
  }
  .pointer {
    transform-origin: 50px 50px;
    transition: transform var(--dur-3) var(--ease-out);
  }
  .pointer line {
    stroke: var(--on-h);
    stroke-width: 5;
    stroke-linecap: round;
  }

  /* Follow the pointer instantly while a gesture is running. */
  .active .value,
  .active .meter,
  .active .pointer {
    transition: none;
  }

  .label {
    font-family: var(--font-display);
    font-stretch: var(--display-stretch);
    font-size: var(--fs-xs);
    letter-spacing: var(--display-tracking);
    text-transform: uppercase;
    color: var(--ink-soft);
    max-width: calc(var(--dial) + var(--s-5));
    text-align: center;
    overflow-wrap: anywhere;
  }

  .disabled {
    opacity: 0.45;
  }
  .disabled .dial {
    cursor: not-allowed;
  }
</style>
