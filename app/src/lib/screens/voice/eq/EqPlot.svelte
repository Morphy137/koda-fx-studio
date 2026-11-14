<script lang="ts">
  // The interactive equaliser graph with the live spectrum faintly behind it. It acquires the
  // visualiser only while mounted, and keeps the spectrum frames in its own raw state so a frame
  // reaches nothing but the graph.
  import { onMount } from "svelte";
  import { engine, visual } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import {
    EqGraph,
    type EqBand,
    type EqBandPatch,
    type EqCurve,
    type Hue,
  } from "$lib/ui/audio";

  interface Props {
    bands: EqBand[];
    /** The backend's response, or null to draw the graph's own approximation. */
    curve: EqCurve | null;
    selectedId: string | null;
    hue: Hue;
    onbandchange: (event: { id: string; patch: EqBandPatch }) => void;
    onbandcommit: (event: { id: string }) => void;
    onbandcontext: (event: { id: string; x: number; y: number }) => void;
  }

  const GRAPH_HEIGHT = "250px";
  const KILO = 1000;

  let {
    bands,
    curve,
    selectedId = $bindable(null),
    hue,
    onbandchange,
    onbandcommit,
    onbandcontext,
  }: Props = $props();

  let spectrum = $state.raw<number[] | null>(null);

  // The graph places the spectrum from the centre of the first band to the centre of the last.
  const edges = $derived(visual.layout?.band_edges_hz ?? null);
  const spectrumMinHz = $derived(edges ? Math.sqrt(edges[0] * edges[1]) : undefined);
  const spectrumMaxHz = $derived(edges ? Math.sqrt(edges[edges.length - 2] * edges[edges.length - 1]) : undefined);

  onMount(() => {
    const release = visual.use();
    const unsubscribe = visual.subscribe((frame) => (spectrum = frame.output.spectrum));
    return () => {
      unsubscribe();
      release();
    };
  });

  $effect(() => {
    if (!engine.running) spectrum = null;
  });

  function bandLabel(band: EqBand): string {
    return t("audio.eq.band", { n: band.id.replace(/^band/, "") });
  }

  function formatBand(band: EqBand): string {
    const parts = [t("audio.unit.hz", { value: Math.round(band.frequencyHz) })];
    if (band.kind === "peak" || band.kind === "lowShelf" || band.kind === "highShelf") {
      parts.push(t("audio.unit.db", { value: band.gainDb.toFixed(1) }));
    }
    parts.push(`${t("audio.param.eq.q")} ${band.q.toFixed(2)}`);
    return parts.join("  ");
  }
</script>

<EqGraph
  {bands}
  {curve}
  {spectrum}
  {spectrumMinHz}
  {spectrumMaxHz}
  bind:selectedId
  curveHue={hue}
  ariaLabel={t("audio.eq.curve_label")}
  {bandLabel}
  format={formatBand}
  formatHz={(hz: number) => (hz >= KILO ? `${hz / KILO}k` : String(hz))}
  active={visual.active}
  {onbandchange}
  {onbandcommit}
  {onbandcontext}
  style="--height: {GRAPH_HEIGHT}"
/>
