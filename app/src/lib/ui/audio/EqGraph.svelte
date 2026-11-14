<script lang="ts">
  // Interactive equaliser display. Backend-agnostic: the caller owns the bands and (ideally) supplies
  // the true response through `curve`. While a node is dragged, or when no `curve` is given, the
  // component draws a local RBJ biquad approximation so the graph reshapes instantly.
  //
  // Drag semantics
  //   peak / shelf nodes:                   x = frequency, y = gain
  //   high-pass, low-pass, notch, band-pass: x = frequency, y = Q (drag up = narrower); the node rests on the 0 dB line
  //   mouse wheel on a node:                 Q (wheel up = narrower), Shift = finer
  //   double-click:                          gain back to 0 dB (Q back to its default for gain-less kinds)
  //   Shift while dragging:                  fine movement
  import type { HTMLAttributes } from "svelte/elements";
  import { nonPassiveWheel, pointerDrag, wheelNotches, type PointerDragOptions } from "./actions";
  import { ballisticStep, SPECTRUM_ATTACK_MS, SPECTRUM_RELEASE_MS } from "./ballistics";
  import { attachCanvasView, type CanvasView, type CanvasViewHandle } from "./canvasView";
  import { EQ_DEFAULT_Q, EQ_DEFAULT_SAMPLE_RATE, bandMagnitudeDb, eqResponseDb, kindHasGain, logFrequencies } from "./eqMath";
  import { hueVars, type Hue } from "./hue";
  import { clamp, dbToNorm, finiteDb } from "./scales";
  import type { EqBand, EqBandPatch, EqCurve } from "./types";

  interface Props extends Omit<HTMLAttributes<HTMLDivElement>, "children" | "onselect"> {
    bands: EqBand[];
    /** True response from the backend. Ignored while a node is dragged (local approximation is used instead). */
    curve?: EqCurve | null;
    /** Faint spectrum drawn behind the curve: band levels in dB, log-spaced from `spectrumMinHz` to `spectrumMaxHz`. */
    spectrum?: ArrayLike<number> | null;
    selectedId?: string | null;
    minHz?: number;
    maxHz?: number;
    /** The graph spans plus and minus this many dB. */
    rangeDb?: number;
    gridDb?: number;
    sampleRate?: number;
    freqMarks?: number[];
    formatHz?: (hz: number) => string;
    formatDb?: (db: number) => string;
    /** Text of the value tag and the slider's value text. Digits by default. */
    format?: (band: EqBand) => string;
    /** Accessible name of a band's node (supplied by the caller). */
    bandLabel?: (band: EqBand) => string;
    ariaLabel?: string;
    spectrumMinHz?: number;
    spectrumMaxHz?: number;
    spectrumMinDb?: number;
    spectrumMaxDb?: number;
    curveHue?: Hue;
    qMin?: number;
    qMax?: number;
    active?: boolean;
    /** Continuous change while dragging, scrolling or using the keyboard. */
    onbandchange?: (event: { id: string; patch: EqBandPatch }) => void;
    /** The gesture ended; persist now. */
    onbandcommit?: (event: { id: string }) => void;
    onselect?: (id: string | null) => void;
    /** Right-click or the context-menu key on a node. */
    onbandcontext?: (event: { id: string; x: number; y: number; event: MouseEvent }) => void;
  }

  let {
    bands,
    curve = null,
    spectrum = null,
    selectedId = $bindable(null),
    minHz = 20,
    maxHz = 20000,
    rangeDb = 24,
    gridDb = 6,
    sampleRate = EQ_DEFAULT_SAMPLE_RATE,
    freqMarks = [50, 100, 200, 500, 1000, 2000, 5000, 10000],
    formatHz = (hz: number) => String(hz),
    formatDb = (db: number) => String(db),
    format = (band: EqBand) => `${Math.round(band.frequencyHz)} ${band.gainDb.toFixed(1)} ${band.q.toFixed(2)}`,
    bandLabel,
    ariaLabel,
    spectrumMinHz = 40,
    spectrumMaxHz = 20000,
    spectrumMinDb = -90,
    spectrumMaxDb = -10,
    curveHue = "accent",
    qMin = 0.1,
    qMax = 18,
    active = true,
    onbandchange,
    onbandcommit,
    onselect,
    onbandcontext,
    class: className,
    ...rest
  }: Props = $props();

  const MARGIN_LEFT = 38;
  const MARGIN_RIGHT = 14;
  const MARGIN_TOP = 14;
  const MARGIN_BOTTOM = 24;
  const LOCAL_POINTS = 160;
  const FINE_DRAG_FACTOR = 0.2;
  /** Vertical pixels that change Q by one octave while dragging a gain-less node. */
  const Q_DRAG_PX_PER_OCTAVE = 70;
  const WHEEL_Q_RATIO = 1.15;
  const WHEEL_Q_FINE_RATIO = 1.03;
  const WHEEL_COMMIT_IDLE_MS = 280;
  const KEY_FREQ_OCTAVES = 1 / 24;
  const KEY_FREQ_FINE_OCTAVES = 1 / 192;
  const KEY_GAIN_DB = 0.5;
  const KEY_GAIN_FINE_DB = 0.1;
  const KEY_Q_OCTAVES = 1 / 6;
  const GAIN_ROUND_DB = 0.1;
  const Q_DECIMALS = 2;
  const GRID_ALPHA = 0.16;
  const ZERO_LINE_ALPHA = 0.55;
  const SPECTRUM_ALPHA = 0.11;
  /** Share of the plot height the loudest spectrum level reaches. */
  const SPECTRUM_HEIGHT_RATIO = 0.7;
  const CURVE_FILL_ALPHA = 0.14;
  const SELECTED_FILL_ALPHA = 0.26;
  const CURVE_LINE_PX = 3;
  const STEM_PX = 3;
  const DIMMED_ALPHA = 0.5;
  const LABEL_FONT_PX = 10;
  const LABEL_MIN_SPACING_PX = 34;
  const TAG_FLIP_PX = 52;
  const TAG_EDGE_PX = 64;

  let root: HTMLDivElement | undefined = $state();
  let canvas: HTMLCanvasElement | undefined = $state();
  let handle: CanvasViewHandle | undefined;
  let width = $state(0);
  let height = $state(0);
  let override = $state<{ id: string; patch: EqBandPatch } | null>(null);

  const plotWidth = $derived(Math.max(width - MARGIN_LEFT - MARGIN_RIGHT, 1));
  const plotHeight = $derived(Math.max(height - MARGIN_TOP - MARGIN_BOTTOM, 1));
  const effectiveBands = $derived.by(() => {
    const current = override;
    if (!current) return bands;
    return bands.map((band) => (band.id === current.id ? { ...band, ...current.patch } : band));
  });
  const dbMarks = $derived.by(() => {
    const marks: number[] = [];
    for (let db = -rangeDb; db <= rangeDb + 1e-9; db += gridDb) marks.push(Math.round(db * 100) / 100);
    return marks;
  });
  const dbLabels = $derived(dbMarks.map((db) => formatDb(db)));
  const freqLabels = $derived(freqMarks.map((hz) => formatHz(hz)));
  const localFrequencies = $derived(logFrequencies(minHz, maxHz, LOCAL_POINTS));

  // ---- Geometry (fractions are 0..1 across / down the plot) ----
  function freqFraction(hz: number): number {
    return Math.log(hz / minHz) / Math.log(maxHz / minHz);
  }
  function gainFraction(db: number): number {
    return (rangeDb - clamp(db, -rangeDb, rangeDb)) / (2 * rangeDb);
  }
  function nodeX(band: EqBand): number {
    return MARGIN_LEFT + clamp(freqFraction(band.frequencyHz), 0, 1) * plotWidth;
  }
  function nodeY(band: EqBand): number {
    return MARGIN_TOP + (kindHasGain(band.kind) ? gainFraction(band.gainDb) : gainFraction(0)) * plotHeight;
  }
  function xToFreq(x: number): number {
    return minHz * Math.pow(maxHz / minHz, clamp((x - MARGIN_LEFT) / plotWidth, 0, 1));
  }
  function yToGain(y: number): number {
    return rangeDb - clamp((y - MARGIN_TOP) / plotHeight, 0, 1) * 2 * rangeDb;
  }
  function roundFrequency(hz: number): number {
    return clamp(Math.round(hz * 10) / 10, minHz, maxHz);
  }
  function roundGain(db: number): number {
    const rounded = Number((Math.round(db / GAIN_ROUND_DB) * GAIN_ROUND_DB).toFixed(1));
    return rounded === 0 ? 0 : rounded;
  }
  function roundQ(q: number): number {
    return Number(clamp(q, qMin, qMax).toFixed(Q_DECIMALS));
  }

  // ---- Local response buffers (recomputed when bands change, never per frame) ----
  const localTotal = new Float64Array(LOCAL_POINTS);
  const localSelected = new Float64Array(LOCAL_POINTS);
  let hasSelectedFill = false;
  let selectedHue: Hue = "accent";
  let spectrumTarget = new Float32Array(0);
  let spectrumShown = new Float32Array(0);
  let spectrumPrimed = false;

  function recompute() {
    eqResponseDb(effectiveBands, localFrequencies, localTotal, sampleRate);
    const selected = effectiveBands.find((band) => band.id === selectedId && band.enabled);
    hasSelectedFill = selected !== undefined;
    if (selected) {
      selectedHue = selected.hue ?? "accent";
      for (let index = 0; index < LOCAL_POINTS; index++) {
        localSelected[index] = bandMagnitudeDb(selected, localFrequencies[index], sampleRate);
      }
    }
    const count = spectrum?.length ?? 0;
    if (spectrumTarget.length !== count) {
      spectrumTarget = new Float32Array(count);
      spectrumShown = new Float32Array(count);
      spectrumPrimed = false;
    }
    for (let index = 0; index < count; index++) spectrumTarget[index] = finiteDb(spectrum![index], spectrumMinDb);
  }

  // ---- Canvas drawing ----
  let cachedPalette: unknown;
  let labelFont = "";

  function traceCurve(
    ctx: CanvasRenderingContext2D,
    gains: ArrayLike<number>,
    frequencies: ArrayLike<number> | undefined,
    left: number,
    top: number,
    plotW: number,
    plotH: number,
  ) {
    const count = gains.length;
    for (let index = 0; index < count; index++) {
      const fraction = frequencies ? freqFraction(frequencies[index]) : index / (count - 1);
      const x = left + clamp(fraction, 0, 1) * plotW;
      const y = top + gainFraction(gains[index]) * plotH;
      if (index === 0) ctx.moveTo(x, y);
      else ctx.lineTo(x, y);
    }
  }

  function fillAgainstZero(
    ctx: CanvasRenderingContext2D,
    gains: ArrayLike<number>,
    frequencies: ArrayLike<number> | undefined,
    color: string,
    alpha: number,
    left: number,
    top: number,
    plotW: number,
    plotH: number,
  ) {
    const zeroY = top + gainFraction(0) * plotH;
    ctx.beginPath();
    traceCurve(ctx, gains, frequencies, left, top, plotW, plotH);
    ctx.lineTo(left + plotW, zeroY);
    ctx.lineTo(left, zeroY);
    ctx.closePath();
    ctx.globalAlpha = alpha;
    ctx.fillStyle = color;
    ctx.fill();
    ctx.globalAlpha = 1;
  }

  function drawGrid(view: CanvasView, left: number, top: number, plotW: number, plotH: number) {
    const { ctx, palette } = view;
    if (cachedPalette !== palette) {
      cachedPalette = palette;
      labelFont = `${LABEL_FONT_PX}px ${palette.fontMono}`;
    }
    ctx.font = labelFont;
    ctx.textBaseline = "middle";
    ctx.fillStyle = palette.onSunkenSoft;

    ctx.textAlign = "right";
    for (let index = 0; index < dbMarks.length; index++) {
      const db = dbMarks[index];
      const y = top + gainFraction(db) * plotH;
      ctx.globalAlpha = db === 0 ? ZERO_LINE_ALPHA : GRID_ALPHA;
      ctx.fillStyle = db === 0 ? palette.onSunken : palette.onSunkenSoft;
      ctx.fillRect(left, y - (db === 0 ? 1 : 0.5), plotW, db === 0 ? 2 : 1);
      ctx.globalAlpha = 1;
      if (Math.round(db / gridDb) % 2 === 0) {
        ctx.fillStyle = palette.onSunkenSoft;
        ctx.fillText(dbLabels[index], left - 6, y);
      }
    }

    ctx.textAlign = "center";
    let lastLabelX = -Infinity;
    for (let index = 0; index < freqMarks.length; index++) {
      const x = left + freqFraction(freqMarks[index]) * plotW;
      ctx.globalAlpha = GRID_ALPHA;
      ctx.fillStyle = palette.onSunkenSoft;
      ctx.fillRect(x - 0.5, top, 1, plotH);
      ctx.globalAlpha = 1;
      if (x - lastLabelX >= LABEL_MIN_SPACING_PX) {
        ctx.fillText(freqLabels[index], x, top + plotH + MARGIN_BOTTOM / 2 + 2);
        lastLabelX = x;
      }
    }
  }

  function drawSpectrum(view: CanvasView, dtMs: number, left: number, top: number, plotW: number, plotH: number): boolean {
    const count = spectrumTarget.length;
    if (count < 2) return false;
    let moving = false;
    for (let index = 0; index < count; index++) {
      if (!spectrumPrimed) spectrumShown[index] = spectrumTarget[index];
      const next = ballisticStep(spectrumShown[index], spectrumTarget[index], dtMs, SPECTRUM_ATTACK_MS, SPECTRUM_RELEASE_MS);
      if (next !== spectrumTarget[index]) moving = true;
      spectrumShown[index] = next;
    }
    spectrumPrimed = true;

    const { ctx, palette } = view;
    const x0 = left + clamp(freqFraction(spectrumMinHz), 0, 1) * plotW;
    const x1 = left + clamp(freqFraction(spectrumMaxHz), 0, 1) * plotW;
    const bottom = top + plotH;
    ctx.beginPath();
    ctx.moveTo(x0, bottom);
    for (let index = 0; index < count; index++) {
      const x = x0 + ((x1 - x0) * index) / (count - 1);
      ctx.lineTo(x, bottom - dbToNorm(spectrumShown[index], spectrumMinDb, spectrumMaxDb) * plotH * SPECTRUM_HEIGHT_RATIO);
    }
    ctx.lineTo(x1, bottom);
    ctx.closePath();
    ctx.globalAlpha = SPECTRUM_ALPHA;
    ctx.fillStyle = palette.onSunkenSoft;
    ctx.fill();
    ctx.globalAlpha = 1;
    return moving;
  }

  function step(view: CanvasView, dtMs: number): boolean {
    const { ctx, palette } = view;
    const left = MARGIN_LEFT;
    const top = MARGIN_TOP;
    const plotW = view.width - MARGIN_LEFT - MARGIN_RIGHT;
    const plotH = view.height - MARGIN_TOP - MARGIN_BOTTOM;
    if (plotW <= 1 || plotH <= 1) return false;

    drawGrid(view, left, top, plotW, plotH);
    const spectrumMoving = drawSpectrum(view, dtMs, left, top, plotW, plotH);

    const useLocal = !curve || override !== null;
    const gains = useLocal ? localTotal : curve!.gainsDb;
    const frequencies = useLocal ? localFrequencies : curve!.frequenciesHz;

    if (hasSelectedFill) {
      fillAgainstZero(ctx, localSelected, localFrequencies, palette.hues[selectedHue].solid, SELECTED_FILL_ALPHA, left, top, plotW, plotH);
    }
    fillAgainstZero(ctx, gains, frequencies, palette.hues[curveHue].solid, CURVE_FILL_ALPHA, left, top, plotW, plotH);

    ctx.beginPath();
    traceCurve(ctx, gains, frequencies, left, top, plotW, plotH);
    ctx.strokeStyle = palette.hues[curveHue].solid;
    ctx.lineWidth = CURVE_LINE_PX;
    ctx.lineJoin = "round";
    ctx.lineCap = "round";
    ctx.stroke();

    const zeroY = top + gainFraction(0) * plotH;
    ctx.lineWidth = STEM_PX;
    const hasSelection = selectedId !== null;
    const list = effectiveBands;
    for (let index = 0; index < list.length; index++) {
      const band = list[index];
      if (!kindHasGain(band.kind)) continue;
      const x = left + clamp(freqFraction(band.frequencyHz), 0, 1) * plotW;
      const y = top + gainFraction(band.gainDb) * plotH;
      ctx.globalAlpha = band.enabled ? (hasSelection && band.id !== selectedId ? DIMMED_ALPHA : 1) : DIMMED_ALPHA / 2;
      ctx.strokeStyle = band.enabled ? palette.hues[band.hue ?? "accent"].solid : palette.onSunkenSoft;
      ctx.beginPath();
      ctx.moveTo(x, zeroY);
      ctx.lineTo(x, y);
      ctx.stroke();
    }
    ctx.globalAlpha = 1;

    return spectrumMoving;
  }

  $effect(() => {
    if (!canvas) return;
    const created = attachCanvasView(canvas, { step, enabled: () => active });
    handle = created;
    return () => {
      created.dispose();
      handle = undefined;
    };
  });

  $effect(() => {
    if (!root) return;
    const observer = new ResizeObserver((entries) => {
      const rect = entries[entries.length - 1].contentRect;
      width = rect.width;
      height = rect.height;
    });
    observer.observe(root);
    return () => observer.disconnect();
  });

  $effect(() => {
    // Touch every field the drawing depends on so in-place edits of $state bands are tracked too.
    for (const band of effectiveBands) void [band.id, band.kind, band.frequencyHz, band.gainDb, band.q, band.enabled, band.hue];
    void [curve, curve?.gainsDb, selectedId, override, minHz, maxHz, rangeDb, gridDb, sampleRate, curveHue, active];
    void [freqMarks, spectrumMinHz, spectrumMaxHz, spectrumMinDb, spectrumMaxDb, dbLabels, freqLabels];
    recompute();
    handle?.kick();
  });

  // ---- Interaction ----
  function emitChange(id: string, patch: EqBandPatch) {
    onbandchange?.({ id, patch });
  }

  function select(id: string | null) {
    selectedId = id;
    onselect?.(id);
  }

  interface DragState {
    x: number;
    y: number;
    q: number;
  }
  const dragState: DragState = { x: 0, y: 0, q: EQ_DEFAULT_Q };

  function dragOptions(band: EqBand): PointerDragOptions {
    return {
      ondown(event) {
        event.preventDefault();
        (event.currentTarget as HTMLElement).focus({ preventScroll: true });
        select(band.id);
        dragState.x = nodeX(band);
        dragState.y = nodeY(band);
        dragState.q = band.q;
        return true;
      },
      onmove(move) {
        const factor = move.event.shiftKey ? FINE_DRAG_FACTOR : 1;
        dragState.x = clamp(dragState.x + move.dx * factor, MARGIN_LEFT, MARGIN_LEFT + plotWidth);
        const frequencyHz = roundFrequency(xToFreq(dragState.x));
        let patch: EqBandPatch;
        if (kindHasGain(band.kind)) {
          dragState.y = clamp(dragState.y + move.dy * factor, MARGIN_TOP, MARGIN_TOP + plotHeight);
          patch = { frequencyHz, gainDb: roundGain(yToGain(dragState.y)) };
        } else {
          dragState.q = clamp(dragState.q * Math.pow(2, (-move.dy * factor) / Q_DRAG_PX_PER_OCTAVE), qMin, qMax);
          patch = { frequencyHz, q: roundQ(dragState.q) };
        }
        override = { id: band.id, patch };
        emitChange(band.id, patch);
      },
      onend(end) {
        override = null;
        if (end.moved) onbandcommit?.({ id: band.id });
      },
    };
  }

  function commit(id: string) {
    onbandcommit?.({ id });
  }

  function onKeyDown(event: KeyboardEvent, band: EqBand) {
    if (event.altKey || event.metaKey || event.ctrlKey) return;
    const fine = event.shiftKey;
    let patch: EqBandPatch | null = null;
    const hasGain = kindHasGain(band.kind);
    switch (event.key) {
      case "ArrowLeft":
      case "ArrowRight": {
        const octaves = (event.key === "ArrowRight" ? 1 : -1) * (fine ? KEY_FREQ_FINE_OCTAVES : KEY_FREQ_OCTAVES);
        patch = { frequencyHz: roundFrequency(band.frequencyHz * Math.pow(2, octaves)) };
        break;
      }
      case "ArrowUp":
      case "ArrowDown": {
        const direction = event.key === "ArrowUp" ? 1 : -1;
        if (hasGain) {
          const stepDb = fine ? KEY_GAIN_FINE_DB : KEY_GAIN_DB;
          patch = { gainDb: roundGain(clamp(band.gainDb + direction * stepDb, -rangeDb, rangeDb)) };
        } else {
          patch = { q: roundQ(band.q * Math.pow(2, direction * (fine ? KEY_Q_OCTAVES / 4 : KEY_Q_OCTAVES))) };
        }
        break;
      }
      case "PageUp":
      case "PageDown": {
        const direction = event.key === "PageUp" ? 1 : -1;
        patch = { q: roundQ(band.q * Math.pow(2, direction * (fine ? KEY_Q_OCTAVES / 4 : KEY_Q_OCTAVES))) };
        break;
      }
      default:
        return;
    }
    event.preventDefault();
    emitChange(band.id, patch);
    commit(band.id);
  }

  let wheelTimer: ReturnType<typeof setTimeout> | undefined;
  function onWheel(event: WheelEvent, band: EqBand) {
    const notches = wheelNotches(event);
    if (notches === 0) return;
    event.preventDefault();
    const ratio = event.shiftKey ? WHEEL_Q_FINE_RATIO : WHEEL_Q_RATIO;
    emitChange(band.id, { q: roundQ(band.q * Math.pow(ratio, notches)) });
    clearTimeout(wheelTimer);
    wheelTimer = setTimeout(() => commit(band.id), WHEEL_COMMIT_IDLE_MS);
  }

  function onDoubleClick(band: EqBand) {
    emitChange(band.id, kindHasGain(band.kind) ? { gainDb: 0 } : { q: EQ_DEFAULT_Q });
    commit(band.id);
  }

  function onContext(event: MouseEvent, band: EqBand) {
    event.preventDefault();
    select(band.id);
    onbandcontext?.({ id: band.id, x: event.clientX, y: event.clientY, event });
  }

  function onBackgroundDown(event: PointerEvent) {
    if (event.target === event.currentTarget) select(null);
  }

  function tagAlign(x: number): "start" | "end" | "center" {
    return x < TAG_EDGE_PX ? "start" : x > width - TAG_EDGE_PX ? "end" : "center";
  }
</script>

<div class={["eq", className]} role="group" aria-label={ariaLabel} bind:this={root} {...rest}>
  <canvas bind:this={canvas}></canvas>
  <div class="nodes" role="presentation" onpointerdown={onBackgroundDown}>
    {#each effectiveBands as band (band.id)}
      {@const x = nodeX(band)}
      {@const y = nodeY(band)}
      {@const hasGain = kindHasGain(band.kind)}
      <div
        class="node"
        class:selected={band.id === selectedId}
        class:dimmed={selectedId !== null && band.id !== selectedId}
        class:off={!band.enabled}
        class:dragging={override?.id === band.id}
        class:below={y < TAG_FLIP_PX}
        data-align={tagAlign(x)}
        style="left:{x}px;top:{y}px;{hueVars(band.hue ?? 'accent')}"
        role="slider"
        tabindex="0"
        aria-label={bandLabel?.(band)}
        aria-orientation="vertical"
        aria-valuemin={hasGain ? -rangeDb : minHz}
        aria-valuemax={hasGain ? rangeDb : maxHz}
        aria-valuenow={hasGain ? band.gainDb : band.frequencyHz}
        aria-valuetext={format(band)}
        use:pointerDrag={dragOptions(band)}
        use:nonPassiveWheel={(event: WheelEvent) => onWheel(event, band)}
        onkeydown={(event) => onKeyDown(event, band)}
        ondblclick={() => onDoubleClick(band)}
        oncontextmenu={(event) => onContext(event, band)}
        onfocus={() => selectedId !== band.id && select(band.id)}
      >
        <span class="dot"></span>
        <span class="tag">{format(band)}</span>
      </div>
    {/each}
  </div>
</div>

<style>
  .eq {
    position: relative;
    width: var(--width, 100%);
    height: var(--height, 260px);
    background: var(--sunken);
    border-radius: var(--r-md);
    overflow: hidden;
    user-select: none;
    -webkit-user-select: none;
  }
  canvas {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    display: block;
  }
  .nodes {
    position: absolute;
    inset: 0;
  }

  .node {
    --hit: 34px;
    position: absolute;
    width: var(--hit);
    height: var(--hit);
    margin: calc(var(--hit) / -2) 0 0 calc(var(--hit) / -2);
    display: grid;
    place-items: center;
    touch-action: none;
    cursor: grab;
    outline: none;
  }
  .node.dragging {
    cursor: grabbing;
  }

  .dot {
    position: relative;
    width: 14px;
    height: 14px;
    border-radius: 50%;
    background: var(--h);
    box-shadow: 0 var(--lift-1) 0 var(--h-deep);
    transition:
      width var(--dur-2) var(--ease-spring),
      height var(--dur-2) var(--ease-spring),
      opacity var(--dur-2) var(--ease-out);
  }
  .dot::after {
    content: "";
    position: absolute;
    inset: 4.5px;
    border-radius: 50%;
    background: var(--thumb);
  }
  .selected .dot,
  .dragging .dot {
    width: 19px;
    height: 19px;
    box-shadow:
      0 var(--lift-1) 0 var(--h-deep),
      0 0 0 4px var(--h-soft);
  }
  .selected .dot::after,
  .dragging .dot::after {
    inset: 6.5px;
  }
  .dimmed .dot {
    opacity: 0.7;
  }
  .off .dot {
    background: var(--on-sunken-soft);
    box-shadow: 0 var(--lift-1) 0 var(--sunken-2);
  }
  .node:focus-visible .dot {
    box-shadow:
      0 var(--lift-1) 0 var(--h-deep),
      var(--focus-ring);
  }

  .tag {
    position: absolute;
    bottom: calc(100% - 4px);
    left: 50%;
    transform: translateX(-50%);
    padding: 3px var(--s-2);
    border-radius: var(--r-xs);
    background: var(--thumb);
    color: var(--track);
    box-shadow: 0 var(--lift-1) 0 var(--thumb-deep);
    font-family: var(--font-mono);
    font-size: var(--fs-xs);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
    pointer-events: none;
    opacity: 0;
    transition: opacity var(--dur-1) var(--ease-out);
    z-index: 2;
  }
  .below .tag {
    bottom: auto;
    top: calc(100% - 4px);
  }
  .node[data-align="start"] .tag {
    left: 0;
    transform: none;
  }
  .node[data-align="end"] .tag {
    left: auto;
    right: 0;
    transform: none;
  }
  .node:hover .tag,
  .node:focus-visible .tag,
  .node.dragging .tag {
    opacity: 1;
  }
</style>
