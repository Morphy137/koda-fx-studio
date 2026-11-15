<script lang="ts">
  import type { HTMLAttributes } from "svelte/elements";
  import { hueStyle, type Hue } from "../hue";
  import Icon from "../icons/Icon.svelte";
  import { press } from "../motion";

  interface Props extends Omit<HTMLAttributes<HTMLDivElement>, "children" | "onchange" | "oninput"> {
    value?: number;
    min?: number;
    max?: number;
    step?: number;
    /** Decimals shown and kept; defaults to the decimals of `step`. */
    precision?: number;
    /** Suffix shown after the number, e.g. "dB" or "ms". */
    unit?: string;
    hue?: Hue;
    disabled?: boolean;
    incrementLabel: string;
    decrementLabel: string;
    /** Pixels of horizontal drag per step. */
    scrubPixels?: number;
    oninput?: (value: number) => void;
    onchange?: (value: number) => void;
    "aria-label"?: string;
    "aria-labelledby"?: string;
  }

  const FINE_DIVISOR = 10;
  const COARSE_MULTIPLIER = 10;
  const SCRUB_THRESHOLD_PX = 3;
  const REPEAT_DELAY_MS = 400;
  const REPEAT_INTERVAL_MS = 70;
  const MIN_CHARS = 3;
  const ICON_SIZE = 18;

  let {
    value = $bindable(0),
    min = -Infinity,
    max = Infinity,
    step = 1,
    precision,
    unit,
    hue = "accent",
    disabled = false,
    incrementLabel,
    decrementLabel,
    scrubPixels = 6,
    oninput,
    onchange,
    class: className,
    style,
    "aria-label": ariaLabel,
    "aria-labelledby": ariaLabelledby,
    ...rest
  }: Props = $props();

  let input: HTMLInputElement | undefined = $state();
  let editing = $state(false);
  let text = $state("");
  let scrubbing = $state(false);

  const decimals = $derived(precision ?? String(step).split(".")[1]?.length ?? 0);
  const shown = $derived(editing ? text : value.toFixed(decimals));

  function clean(raw: number, places = decimals): number {
    return Math.min(max, Math.max(min, Number(raw.toFixed(places))));
  }

  function commit(next: number, final: boolean) {
    if (next !== value) {
      value = next;
      oninput?.(next);
    }
    if (final) onchange?.(next);
  }

  function nudge(direction: 1 | -1, multiplier = 1, fine = false) {
    const unitStep = fine ? step / FINE_DIVISOR : step;
    commit(clean(value + direction * unitStep * multiplier, decimals + (fine ? 1 : 0)), true);
  }

  /* ---- Typing ---- */
  function beginEdit() {
    editing = true;
    text = value.toFixed(decimals);
  }

  function endEdit(apply: boolean) {
    const parsed = Number(text.trim().replace(",", "."));
    editing = false;
    if (apply && text.trim() !== "" && Number.isFinite(parsed)) commit(clean(parsed), true);
  }

  function oninputKey(event: KeyboardEvent) {
    const fine = event.shiftKey;
    switch (event.key) {
      case "ArrowUp":
        nudge(1, 1, fine);
        break;
      case "ArrowDown":
        nudge(-1, 1, fine);
        break;
      case "PageUp":
        nudge(1, COARSE_MULTIPLIER);
        break;
      case "PageDown":
        nudge(-1, COARSE_MULTIPLIER);
        break;
      case "Enter":
        endEdit(true);
        input?.select();
        break;
      case "Escape":
        endEdit(false);
        input?.blur();
        break;
      default:
        return;
    }
    event.preventDefault();
    if (editing) text = value.toFixed(decimals);
  }

  /* ---- Scrubbing ---- */
  let scrub: { pointerId: number; startX: number; startValue: number; moved: boolean } | null = null;

  function onscrubdown(event: PointerEvent) {
    if (disabled || event.button !== 0 || editing) return;
    event.preventDefault();
    (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
    scrub = { pointerId: event.pointerId, startX: event.clientX, startValue: value, moved: false };
  }

  function onscrubmove(event: PointerEvent) {
    if (!scrub) return;
    const delta = event.clientX - scrub.startX;
    if (!scrub.moved && Math.abs(delta) < SCRUB_THRESHOLD_PX) return;
    scrub.moved = true;
    scrubbing = true;
    const pixelsPerStep = event.shiftKey ? scrubPixels * FINE_DIVISOR : scrubPixels;
    const unitStep = event.shiftKey ? step / FINE_DIVISOR : step;
    commit(clean(scrub.startValue + Math.round(delta / pixelsPerStep) * unitStep, decimals + (event.shiftKey ? 1 : 0)), false);
  }

  function onscrubup(event: PointerEvent) {
    if (!scrub) return;
    const { moved, pointerId } = scrub;
    scrub = null;
    scrubbing = false;
    (event.currentTarget as HTMLElement).releasePointerCapture(pointerId);
    if (moved) {
      onchange?.(value);
    } else {
      input?.focus();
      input?.select();
    }
  }

  /* ---- Steppers with press-and-hold repeat ---- */
  let repeatTimer: ReturnType<typeof setTimeout> | undefined;
  let repeatInterval: ReturnType<typeof setInterval> | undefined;

  function stopRepeat() {
    clearTimeout(repeatTimer);
    clearInterval(repeatInterval);
  }

  function startRepeat(event: PointerEvent, direction: 1 | -1) {
    if (disabled || event.button !== 0) return;
    nudge(direction, 1, event.shiftKey);
    repeatTimer = setTimeout(() => {
      repeatInterval = setInterval(() => nudge(direction), REPEAT_INTERVAL_MS);
    }, REPEAT_DELAY_MS);
  }

  function keyboardStep(event: MouseEvent, direction: 1 | -1) {
    // Pointer clicks were handled on pointerdown; detail 0 means Enter/Space.
    if (event.detail === 0) nudge(direction);
  }

  $effect(() => stopRepeat);
</script>

<div
  class={["number", disabled && "disabled", scrubbing && "scrubbing", className]}
  style="{hueStyle(hue)}{style ?? ''}"
  role="group"
  {...rest}
>
  <button
    type="button"
    class="step slab"
    aria-label={decrementLabel}
    disabled={disabled || value <= min}
    onpointerdown={(event) => startRepeat(event, -1)}
    onpointerup={stopRepeat}
    onpointerleave={stopRepeat}
    onpointercancel={stopRepeat}
    onclick={(event) => keyboardStep(event, -1)}
    use:press
  >
    <Icon name="minus" size={ICON_SIZE} />
  </button>
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="readout"
    onpointerdown={onscrubdown}
    onpointermove={onscrubmove}
    onpointerup={onscrubup}
    onpointercancel={onscrubup}
  >
    <input
      bind:this={input}
      value={shown}
      inputmode="decimal"
      role="spinbutton"
      aria-valuenow={value}
      aria-valuemin={Number.isFinite(min) ? min : undefined}
      aria-valuemax={Number.isFinite(max) ? max : undefined}
      aria-valuetext={unit ? `${value.toFixed(decimals)} ${unit}` : undefined}
      aria-label={ariaLabel}
      aria-labelledby={ariaLabelledby}
      {disabled}
      style:width="{Math.max(MIN_CHARS, shown.length) + 1}ch"
      onfocus={beginEdit}
      onblur={() => endEdit(true)}
      oninput={(event) => (text = event.currentTarget.value)}
      onkeydown={oninputKey}
    />
    {#if unit}<span class="unit">{unit}</span>{/if}
  </div>
  <button
    type="button"
    class="step slab"
    aria-label={incrementLabel}
    disabled={disabled || value >= max}
    onpointerdown={(event) => startRepeat(event, 1)}
    onpointerup={stopRepeat}
    onpointerleave={stopRepeat}
    onpointercancel={stopRepeat}
    onclick={(event) => keyboardStep(event, 1)}
    use:press
  >
    <Icon name="plus" size={ICON_SIZE} />
  </button>
</div>

<style>
  .number {
    display: inline-flex;
    align-items: stretch;
    gap: var(--s-1);
    height: var(--ctl-md);
  }

  .readout {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: var(--s-1);
    min-width: 88px;
    padding: 0 var(--s-3);
    border-radius: var(--r-md);
    background: var(--sunken);
    color: var(--on-sunken);
    box-shadow: 0 var(--lift-1) 0 var(--shadow-color);
    cursor: ew-resize;
    touch-action: none;
    transition: box-shadow var(--dur-2) var(--ease-out);
  }

  .readout:focus-within {
    box-shadow:
      var(--focus-ring),
      0 var(--lift-1) 0 var(--shadow-color);
  }

  .scrubbing .readout {
    background: var(--sunken-2);
  }

  input {
    padding: 0;
    border: 0;
    outline: 0;
    background: transparent;
    color: inherit;
    caret-color: var(--accent);
    font-family: var(--font-mono);
    font-size: var(--fs-md);
    text-align: center;
    cursor: inherit;
  }

  input:focus {
    cursor: text;
  }

  .unit {
    color: var(--on-sunken-soft);
    font-size: var(--fs-sm);
  }

  .step {
    display: grid;
    place-items: center;
    flex: none;
    width: var(--ctl-md);
    border-radius: var(--r-md);
    background: var(--c);
    color: var(--on-c);
  }

  .step:disabled {
    background: var(--track-off);
    color: var(--ink-faint);
    --shade: var(--shadow-color);
  }

  .disabled .readout {
    background: var(--track-off);
    color: var(--ink-faint);
    cursor: not-allowed;
  }
</style>
