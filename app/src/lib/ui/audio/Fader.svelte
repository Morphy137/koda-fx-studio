<script lang="ts">
  import type { Snippet } from "svelte";
  import type { HTMLAttributes } from "svelte/elements";
  import { withHue, type Hue } from "./hue";
  import type { FaderTick } from "./types";
  import ReadoutField from "./ReadoutField.svelte";
  import {
    clamp,
    defaultFormat,
    normToValue,
    parseNumber,
    resolveScale,
    snapToStep,
    valueToNorm,
    type Scale,
  } from "./scales";
  import { valueControl } from "./valueControl";

  interface Props
    extends Omit<HTMLAttributes<HTMLDivElement>, "oninput" | "onchange" | "children"> {
    value?: number;
    min?: number;
    max?: number;
    step?: number;
    defaultValue?: number;
    scale?: Scale;
    orientation?: "vertical" | "horizontal";
    hue?: Hue;
    /** Draws the fader on a tall solid-colour channel strip. */
    strip?: boolean;
    /** Length of the fader travel area as a CSS length. */
    length?: string;
    disabled?: boolean;
    label?: string;
    ariaLabel?: string;
    editLabel?: string;
    format?: (value: number) => string;
    parse?: (text: string) => number | null;
    ticks?: FaderTick[];
    /** Level meter placed beside the slot, aligned to the cap travel. Give it `--length: 100%`. */
    meter?: Snippet;
    showReadout?: boolean;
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
    orientation = "vertical",
    hue = "accent",
    strip = false,
    length = "180px",
    disabled = false,
    label,
    ariaLabel,
    editLabel,
    format,
    parse = parseNumber,
    ticks = [],
    meter,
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

  const DEFAULT_STEP_NORM = 0.01;

  const vertical = $derived(orientation === "vertical");
  const spec = $derived({ min, max, scale });
  const norm = $derived(valueToNorm(value, spec));
  const resetValue = $derived(defaultValue ?? min);
  const stepNorm = $derived(
    step > 0 && resolveScale(spec) === "linear" && max !== min
      ? Math.abs(step / (max - min))
      : DEFAULT_STEP_NORM,
  );
  const tickLabelChars = $derived(Math.max(0, ...ticks.map((tick) => tick.label?.length ?? 0)));
  const text = $derived(format ? format(value) : defaultFormat(value, spec, step));
  const name = $derived(ariaLabel ?? label);

  let adjusting = $state(false);
  let travel: HTMLDivElement | undefined = $state();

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

  function travelLength(): number {
    const rect = travel?.getBoundingClientRect();
    if (!rect) return 1;
    return vertical ? rect.height : rect.width;
  }

  /** Track presses jump the cap under the pointer; presses on the cap itself grab it in place. */
  function jumpTo(event: PointerEvent): number | null {
    const rect = travel?.getBoundingClientRect();
    if (!rect || (event.target as Element | null)?.closest(".cap")) return null;
    return vertical
      ? 1 - (event.clientY - rect.top) / rect.height
      : (event.clientX - rect.left) / rect.width;
  }
</script>

<div
  class={["fader", vertical ? "vertical" : "horizontal", className]}
  class:strip
  class:active={adjusting}
  class:disabled
  style={withHue(hue, `--fader-length:${length}${style ? `;${style}` : ""}`)}
  {...rest}
>
  {#if label}
    <span class="label">{label}</span>
  {/if}

  <div class="body">
    {#if ticks.length > 0}
      <div class="ticks" aria-hidden="true" style:--label-chars={tickLabelChars}>
        {#each ticks as tick (tick.value)}
          <span class="tick" style:--p={valueToNorm(tick.value, spec)}>
            {#if tick.label}<span class="tick-label">{tick.label}</span>{/if}
            <i></i>
          </span>
        {/each}
      </div>
    {/if}

    <div
      class="well"
      role="slider"
      tabindex={disabled ? -1 : 0}
      aria-label={name}
      aria-valuemin={min}
      aria-valuemax={max}
      aria-valuenow={value}
      aria-valuetext={text}
      aria-orientation={orientation}
      aria-disabled={disabled || undefined}
      use:valueControl={{
        axis: vertical ? "y" : "x",
        disabled,
        wheel,
        norm,
        stepNorm,
        pixelsFullRange: travelLength,
        jumpTo,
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
      <div class="slot"></div>
      <div class="travel" bind:this={travel}>
        <div class="cap" style:--t={norm}><i class="stripe"></i></div>
      </div>
    </div>

    {#if meter}
      <div class="meter" style="--length:100%">{@render meter()}</div>
    {/if}
  </div>

  {#if showReadout}
    <ReadoutField {text} active={adjusting} {disabled} {editLabel} oncommit={commitTyped} />
  {/if}
</div>

<style>
  .fader {
    --cap-long: 22px;
    --cap-wide: 36px;
    --well: 38px;
    --slot: 6px;
    display: inline-flex;
    flex-direction: column;
    align-items: center;
    gap: var(--s-2);
    color: var(--ink);
    font-family: var(--font-body);
    user-select: none;
    -webkit-user-select: none;
  }

  .strip {
    background: var(--h);
    color: var(--on-h);
    padding: var(--s-4) var(--s-3);
    border-radius: var(--r-md);
    box-shadow: 0 var(--lift-2) 0 var(--h-deep);
  }

  .label {
    font-family: var(--font-display);
    font-stretch: var(--display-stretch);
    font-size: var(--fs-xs);
    letter-spacing: var(--display-tracking);
    text-transform: uppercase;
    color: var(--ink-soft);
    text-align: center;
  }
  .strip .label {
    color: var(--on-h);
  }
  .strip :global(.readout:not(.active)) {
    color: var(--on-h);
  }
  .strip :global(.readout:hover:not(:disabled)) {
    background: var(--h-deep);
  }

  /* ---- Layout: the body is padded by half a cap so the travel area is the cap-centre range ---- */
  .body {
    display: grid;
    align-items: stretch;
  }
  .vertical .body {
    grid-template-columns: auto var(--well) auto;
    height: var(--fader-length);
    box-sizing: content-box;
    padding-block: calc(var(--cap-long) / 2);
    column-gap: var(--s-2);
  }
  .horizontal .body {
    grid-template-rows: minmax(var(--s-1), auto) var(--well) minmax(var(--s-1), auto);
    width: var(--fader-length);
    box-sizing: content-box;
    padding-inline: calc(var(--cap-long) / 2);
    row-gap: var(--s-1);
  }

  /* Explicit tracks keep the well in its fixed-size track even when there are no ticks or meter. */
  .vertical .ticks {
    grid-column: 1;
  }
  .vertical .well {
    grid-column: 2;
  }
  .vertical .meter {
    grid-column: 3;
  }
  .horizontal .ticks {
    grid-row: 1;
  }
  .horizontal .well {
    grid-row: 2;
  }
  .horizontal .meter {
    grid-row: 3;
  }

  .well {
    position: relative;
    touch-action: none;
    outline: none;
    border-radius: var(--r-sm);
  }
  .vertical .well {
    cursor: ns-resize;
  }
  .horizontal .well {
    cursor: ew-resize;
  }
  .well:focus-visible {
    box-shadow: var(--focus-ring);
  }

  .slot {
    position: absolute;
    background: var(--track);
    border-radius: var(--r-pill);
  }
  .vertical .slot {
    inset-block: calc(var(--cap-long) / -2);
    inset-inline: calc(50% - var(--slot) / 2);
  }
  .horizontal .slot {
    inset-inline: calc(var(--cap-long) / -2);
    inset-block: calc(50% - var(--slot) / 2);
  }

  .travel {
    position: absolute;
    inset: 0;
  }

  .cap {
    position: absolute;
    border-radius: var(--r-xs);
    background: var(--h);
    box-shadow: 0 var(--lift-2) 0 var(--h-deep);
    transition:
      bottom var(--dur-3) var(--ease-out),
      left var(--dur-3) var(--ease-out);
  }
  .vertical .cap {
    width: var(--cap-wide);
    height: var(--cap-long);
    left: 50%;
    bottom: calc(var(--t) * 100%);
    transform: translate(-50%, 50%);
  }
  .horizontal .cap {
    width: var(--cap-long);
    height: var(--cap-wide);
    top: 50%;
    left: calc(var(--t) * 100%);
    transform: translate(-50%, -50%);
  }
  .active .cap {
    transition: none;
  }

  .stripe {
    position: absolute;
    background: var(--thumb);
    border-radius: var(--r-pill);
  }
  .vertical .stripe {
    inset-inline: 7px;
    top: calc(50% - 2px);
    height: 4px;
  }
  .horizontal .stripe {
    inset-block: 7px;
    left: calc(50% - 2px);
    width: 4px;
  }

  /* On a coloured channel strip the cap turns cream with a coloured stripe, as in the reference. */
  .strip .cap {
    background: var(--thumb);
    box-shadow: 0 var(--lift-2) 0 var(--thumb-deep);
  }
  .strip .stripe {
    background: var(--h-deep);
  }

  /* ---- Ticks ---- */
  .ticks {
    position: relative;
    font-family: var(--font-mono);
    font-size: var(--fs-xs);
    color: var(--ink-soft);
  }
  .strip .ticks {
    color: var(--on-h);
  }
  .tick {
    position: absolute;
    display: flex;
    align-items: center;
    gap: var(--s-1);
    white-space: nowrap;
  }
  .tick i {
    display: block;
    background: currentColor;
    opacity: 0.55;
    border-radius: var(--r-pill);
  }
  .vertical .ticks {
    min-width: calc(var(--label-chars, 0) * 1ch + 16px);
  }
  .vertical .tick {
    right: 0;
    bottom: calc(var(--p) * 100%);
    transform: translateY(50%);
  }
  .vertical .tick i {
    width: 8px;
    height: 2px;
  }
  .horizontal .ticks {
    min-height: 24px;
  }
  .horizontal .tick {
    flex-direction: column;
    bottom: 0;
    left: calc(var(--p) * 100%);
    transform: translateX(-50%);
    gap: 2px;
  }
  .horizontal .tick i {
    width: 2px;
    height: 8px;
  }

  .meter {
    display: flex;
    align-items: stretch;
    min-height: 0;
  }

  .disabled {
    opacity: 0.45;
  }
  .disabled .well {
    cursor: not-allowed;
  }
</style>
