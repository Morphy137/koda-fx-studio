<script lang="ts">
  // Developer gallery for the audio controls and visualisers. Plain English strings are allowed here
  // (the only exception to the i18n rule). Renders in a normal browser with no Tauri backend.
  import { onMount } from "svelte";
  import "../../../lib/ui/tokens.css";
  import {
    Badge,
    CardGrid,
    CardTile,
    IconButton,
    ItemPicker,
    ModulePanel,
    Toggle,
    type IconName,
    type ItemPickerOption,
  } from "$lib/ui";
  import {
    DonutRing,
    EqGraph,
    Fader,
    GainReductionMeter,
    Gauge,
    HUES,
    Knob,
    LedMeter,
    LevelMeter,
    LoudnessBar,
    SortableStrip,
    SpectrumBars,
    WaveformScope,
    eqResponseDb,
    logFrequencies,
    type EqBand,
    type EqBandPatch,
    type EqCurve,
    type Hue,
    type SortableAnnouncement,
    type SortableItem,
  } from "$lib/ui/audio";

  // ---------------------------------------------------------------- toolbar
  const THEMES = ["retro-cream", "midnight-mod", "mint-soda", "sunset-tape", "mono-ink"];
  const ACCENTS = ["orange", "red", "yellow", "green", "blue", "purple"];
  const MOTIONS = ["full", "reduced"];
  let theme = $state("retro-cream");
  let accent = $state("orange");
  let motion = $state("full");

  $effect(() => {
    const root = document.documentElement;
    root.dataset.theme = theme;
    root.dataset.accent = accent;
    root.dataset.motion = motion;
  });

  // ---------------------------------------------------------------- controls
  let gain = $state(0);
  let threshold = $state(-24);
  let frequency = $state(1000);
  let ratio = $state(4);
  let pan = $state(0);
  let mix = $state(60);
  let lastEvent = $state("none yet");

  let faderValues = $state([-6, -12, -18, -9, -3]);
  let plainFader = $state(-10);
  let horizontalFader = $state(0.4);
  const FADER_HUES: Hue[] = ["red", "green", "blue", "orange", "yellow"];
  const FADER_TICKS = [
    { value: 6, label: "6" },
    { value: 0, label: "0" },
    { value: -12, label: "12" },
    { value: -24, label: "24" },
    { value: -48, label: "48" },
  ];

  const formatDb = (value: number) => `${value > 0 ? "+" : ""}${value.toFixed(1)}`;
  const formatHz = (value: number) => (value >= 1000 ? `${(value / 1000).toFixed(2)}k` : value.toFixed(0));
  const formatPercent = (value: number) => `${value.toFixed(0)}%`;

  // ---------------------------------------------------------------- simulated signal
  const SIM_INTERVAL_MS = 33;
  const BAND_COUNT = 48;
  const LED_CHANNELS = 14;
  const BUCKETS_PER_SECOND = 100;

  let rmsL = $state(-40);
  let peakL = $state(-36);
  let rmsR = $state(-42);
  let peakR = $state(-38);
  let reduction = $state(0);
  let shortLufs = $state(-16);
  let momentaryLufs = $state(-16);
  let spectrumOut = $state.raw<number[]>(new Array(BAND_COUNT).fill(-80));
  let spectrumIn = $state.raw<number[]>(new Array(BAND_COUNT).fill(-80));
  let ledLevels = $state.raw<number[]>(new Array(LED_CHANNELS).fill(0));
  let scopes = $state<Record<string, { push(min: number, max: number): void } | undefined>>({});
  let clippedL = $state(false);
  let active = $state(true);

  function noise(amount: number): number {
    return (Math.random() - 0.5) * amount;
  }

  onMount(() => {
    let time = 0;
    let bucketCarry = 0;
    let last = performance.now();

    const timer = setInterval(() => {
      const now = performance.now();
      const dt = (now - last) / 1000;
      last = now;
      time += dt;

      const envelope = 0.5 + 0.5 * Math.sin(time * 1.3) * Math.sin(time * 0.37 + 1);
      const burst = Math.random() < 0.006 ? 9 : 0;
      rmsL = -46 + envelope * 32 + noise(3);
      peakL = Math.min(rmsL + 5 + Math.random() * 4 + burst, 1.5);
      rmsR = rmsL - 2 + noise(3);
      peakR = Math.min(rmsR + 5 + Math.random() * 4, 0);
      reduction = Math.max(0, Math.min(24, (rmsL + 20) * 0.9 + noise(0.6)));
      shortLufs = -16 + 5 * Math.sin(time * 0.25) + noise(0.2);
      momentaryLufs = shortLufs + 3 * Math.sin(time * 1.7) + noise(1);

      spectrumIn = Array.from({ length: BAND_COUNT }, (_, index) => {
        const centre = 12 + 10 * Math.sin(time * 0.8);
        const bump = Math.exp(-Math.pow((index - centre) / 7, 2));
        const tilt = -index * 0.55;
        return -34 + tilt + 20 * bump * envelope + noise(6);
      });
      spectrumOut = spectrumIn.map((level, index) => level + (index > 14 && index < 30 ? 3 : -1) + noise(1));
      ledLevels = Array.from({ length: LED_CHANNELS }, (_, index) => {
        const bump = Math.exp(-Math.pow((index - (6 + 5 * Math.sin(time * 1.1))) / 3.5, 2));
        return Math.min(1, Math.max(0, 0.12 + 0.85 * bump * envelope + Math.random() * 0.12));
      });

      bucketCarry += dt * BUCKETS_PER_SECOND;
      const count = Math.floor(bucketCarry);
      bucketCarry -= count;
      for (let index = 0; index < count; index++) {
        const voice = Math.abs(Math.sin(time * 2.1)) * Math.abs(Math.sin(time * 0.6 + 0.5));
        const amplitude = Math.min(1, voice * (0.55 + Math.random() * 0.45));
        scopes.voice?.push(-amplitude, amplitude);
        const swell = Math.abs(Math.sin(time * 1.4 + 2)) ** 2;
        scopes.mint?.push(-swell * (0.4 + Math.random() * 0.3), swell * (0.4 + Math.random() * 0.3));
        const pulse = Math.max(0, Math.sin(time * 4)) ** 3;
        scopes.music?.push(-pulse * (0.6 + Math.random() * 0.4), pulse * (0.6 + Math.random() * 0.4));
        scopes.dark?.push(-amplitude * 0.8, amplitude * 0.8);
      }
    }, SIM_INTERVAL_MS);

    return () => clearInterval(timer);
  });

  // ---------------------------------------------------------------- equaliser
  let bands = $state<EqBand[]>([
    { id: "hp", kind: "highPass", frequencyHz: 80, gainDb: 0, q: 0.71, enabled: true, hue: "purple" },
    { id: "low", kind: "lowShelf", frequencyHz: 140, gainDb: 3, q: 0.71, enabled: true, hue: "red" },
    { id: "mud", kind: "peak", frequencyHz: 300, gainDb: -3.5, q: 1.2, enabled: true, hue: "orange" },
    { id: "pres", kind: "peak", frequencyHz: 3200, gainDb: 4, q: 1.4, enabled: true, hue: "green" },
    { id: "notch", kind: "notch", frequencyHz: 6200, gainDb: 0, q: 6, enabled: false, hue: "yellow" },
    { id: "air", kind: "highShelf", frequencyHz: 9500, gainDb: 2.5, q: 0.71, enabled: true, hue: "blue" },
  ]);
  let selectedBand = $state<string | null>("pres");
  let contextNote = $state("");

  const CURVE_POINTS = 160;
  const curveFrequencies = logFrequencies(20, 20000, CURVE_POINTS);
  const curve: EqCurve = $derived({
    frequenciesHz: curveFrequencies,
    gainsDb: eqResponseDb(bands, curveFrequencies, new Float64Array(CURVE_POINTS)),
  });

  function applyBandPatch(event: { id: string; patch: EqBandPatch }) {
    bands = bands.map((band) => (band.id === event.id ? { ...band, ...event.patch } : band));
  }

  // ---------------------------------------------------------------- sortable strips
  const MODULES: SortableItem[] = [
    { id: "input", fixed: true },
    { id: "gate" },
    { id: "eq" },
    { id: "comp" },
    { id: "deess" },
    { id: "sat" },
    { id: "limit" },
    { id: "output", fixed: true },
  ];
  const MODULE_INFO: Record<string, { name: string; hue: Hue }> = {
    input: { name: "Input", hue: "blue" },
    gate: { name: "Gate", hue: "green" },
    eq: { name: "EQ", hue: "purple" },
    comp: { name: "Compressor", hue: "orange" },
    deess: { name: "De-esser", hue: "red" },
    sat: { name: "Saturation", hue: "yellow" },
    limit: { name: "Limiter", hue: "accent" },
    output: { name: "Output", hue: "blue" },
  };
  let horizontalItems = $state<SortableItem[]>(MODULES);
  let verticalItems = $state<SortableItem[]>(MODULES.filter((entry) => !entry.fixed));
  let announcement = $state("nothing announced yet");

  function applyOrder(source: SortableItem[], order: string[]): SortableItem[] {
    return order.flatMap((id) => source.find((entry) => entry.id === id) ?? []);
  }

  function announce(message: SortableAnnouncement) {
    announcement = `${message.type}: ${MODULE_INFO[message.id].name}, position ${message.position} of ${message.total}`;
  }

  // ---------------------------------------------------------------- module panel & controls
  interface DemoModule {
    id: string;
    name: string;
    icon: IconName;
    hue: Hue;
    enabled: boolean;
  }

  let demoModules = $state<DemoModule[]>([
    { id: "ir", name: "IR Reverb", icon: "fx-reverb", hue: "green", enabled: true },
    { id: "delay", name: "Stereo Delay", icon: "fx-delay", hue: "blue", enabled: false },
    { id: "pitch", name: "Pitch Shift", icon: "fx-pitch", hue: "purple", enabled: true },
  ]);
  let selectedModuleId = $state("ir");
  const selectedModule = $derived(demoModules.find((entry) => entry.id === selectedModuleId) ?? demoModules[0]);

  let irItems = $state<ItemPickerOption[]>([
    { value: "hall", label: "Cathedral_Hall_Stereo.wav", meta: "2.4 s" },
    { value: "plate", label: "Warm_Studio_Plate_48kHz_Long_Name.wav", meta: "1.6 s" },
    { value: "missing", label: "Broken_Room.wav", badge: "Missing", badgeHue: "danger" },
  ]);
  let irSelected = $state<string | null>("hall");
  let irAddCounter = 1;

  let irPreDelay = $state(12);
  let irMix = $state(35);
  let delayTime = $state(240);
  let delayFeedback = $state(30);
  let pitchSemi = $state(3);
  let pitchFormant = $state(-1.5);

  function setDemoModuleEnabled(id: string, enabled: boolean) {
    demoModules = demoModules.map((entry) => (entry.id === id ? { ...entry, enabled } : entry));
  }

  function resetSelectedModule() {
    if (selectedModule.id === "ir") {
      irPreDelay = 12;
      irMix = 35;
    } else if (selectedModule.id === "delay") {
      delayTime = 240;
      delayFeedback = 30;
    } else {
      pitchSemi = 0;
      pitchFormant = 0;
    }
  }

  function addDemoIr() {
    const num = irAddCounter++;
    const id = `ir-${num}`;
    irItems = [...irItems, { value: id, label: `Custom_Room_${num}.wav`, meta: "1.2 s" }];
    irSelected = id;
  }

  function replaceDemoIr(id: string) {
    irItems = irItems.map((entry) =>
      entry.value === id ? { value: id, label: "Replaced_Studio_Hall.wav", meta: "1.8 s" } : entry,
    );
  }

  function removeDemoIr(id: string) {
    irItems = irItems.filter((entry) => entry.value !== id);
    if (irSelected === id) irSelected = null;
  }
</script>

<svelte:head>
  <title>Audio controls gallery</title>
</svelte:head>

<div class="page">
  <header class="toolbar">
    <h1>Audio controls</h1>
    <div class="group" role="group" aria-label="Theme">
      {#each THEMES as name (name)}
        <button type="button" class:on={theme === name} onclick={() => (theme = name)}>{name}</button>
      {/each}
    </div>
    <div class="group" role="group" aria-label="Accent">
      {#each ACCENTS as name (name)}
        <button type="button" class:on={accent === name} onclick={() => (accent = name)}>{name}</button>
      {/each}
    </div>
    <div class="group" role="group" aria-label="Motion">
      {#each MOTIONS as name (name)}
        <button type="button" class:on={motion === name} onclick={() => (motion = name)}>{name}</button>
      {/each}
    </div>
    <label class="check"><input type="checkbox" bind:checked={active} /> visualisers active</label>
  </header>

  <!-- ============================================================ KNOBS -->
  <section>
    <h2>Knob</h2>
    <p class="note">
      Drag vertically, Shift = fine, Ctrl/Alt = coarse, wheel, arrows / PageUp / PageDown / Home / End,
      double-click or Alt-click resets, click the number to type. Last event: <code>{lastEvent}</code>
    </p>
    <div class="row">
      <Knob
        bind:value={gain}
        min={-24}
        max={24}
        step={0.1}
        bipolar
        label="Gain"
        ariaLabel="Gain"
        format={formatDb}
        oninput={(v: number) => (lastEvent = `input ${v}`)}
        onchange={(v: number) => (lastEvent = `change ${v}`)}
        ongesturestart={() => (lastEvent = "gesture start")}
        ongestureend={() => (lastEvent = "gesture end")}
      />
      <Knob bind:value={frequency} min={20} max={20000} scale="log" step={1} hue="blue" label="Freq" format={formatHz} defaultValue={1000} />
      <Knob bind:value={threshold} min={-60} max={0} step={0.5} hue="orange" label="Threshold" format={formatDb} size="lg" meter={{ from: threshold, to: threshold + reduction }} />
      <Knob bind:value={ratio} min={1} max={20} step={0.1} hue="red" label="Ratio" format={(v: number) => `${v.toFixed(1)}:1`} defaultValue={4} />
      <Knob bind:value={pan} min={-1} max={1} bipolar hue="purple" label="Pan" format={(v: number) => (v === 0 ? "0" : v.toFixed(2))} />
      <Knob bind:value={mix} min={0} max={100} step={1} hue="green" label="Mix" size="sm" format={formatPercent} defaultValue={100} />
      <Knob value={30} min={0} max={100} hue="yellow" label="Disabled" disabled size="sm" />
    </div>
    <div class="row">
      {#each HUES as hue (hue)}
        <Knob value={35 + HUES.indexOf(hue) * 9} min={0} max={100} {hue} size="sm" ariaLabel={hue} format={(v: number) => v.toFixed(0)} />
      {/each}
    </div>
  </section>

  <!-- ============================================================ FADERS -->
  <section>
    <h2>Fader</h2>
    <p class="note">Same interaction contract as the knob. Click on the slot to jump. Meters sit beside the slot, aligned to the cap travel.</p>
    <div class="row top">
      {#each FADER_HUES as hue, index (hue)}
        <Fader
          bind:value={faderValues[index]}
          min={-60}
          max={6}
          step={0.1}
          defaultValue={0}
          {hue}
          strip
          length="200px"
          label={`Ch ${index + 1}`}
          format={formatDb}
          ticks={FADER_TICKS}
        >
          {#snippet meter()}
            <LevelMeter
              rmsDb={index % 2 === 0 ? rmsL : rmsR}
              peakDb={index % 2 === 0 ? peakL : peakR}
              minDb={-60}
              maxDb={0}
              {active}
              style="width: 14px"
            />
          {/snippet}
        </Fader>
      {/each}
      <Fader bind:value={plainFader} min={-60} max={6} step={0.1} defaultValue={0} hue="orange" length="200px" label="Plain" format={formatDb} ticks={FADER_TICKS} />
      <div class="stack">
        <Fader bind:value={horizontalFader} min={0} max={1} step={0.01} defaultValue={0.5} hue="blue" orientation="horizontal" length="220px" label="Horizontal" format={(v: number) => v.toFixed(2)} ticks={[{ value: 0, label: "0" }, { value: 0.5, label: "5" }, { value: 1, label: "10" }]} />
        <Fader value={0.5} min={0} max={1} orientation="horizontal" length="220px" hue="green" strip disabled label="Disabled" />
      </div>
    </div>
  </section>

  <!-- ============================================================ METERS -->
  <section>
    <h2>Meters</h2>
    <div class="row top">
      <figure>
        <LevelMeter rmsDb={rmsL} peakDb={peakL} scale clipLabel="Clip" bind:clipped={clippedL} {active} style="--length: 200px" />
        <figcaption>LevelMeter, clip latch ({clippedL ? "clipped" : "clean"}), click the top bar to clear</figcaption>
      </figure>
      <figure>
        <LevelMeter rmsDb={rmsR} peakDb={peakR} orientation="horizontal" scale {active} style="--length: 260px" />
        <figcaption>horizontal</figcaption>
      </figure>
      <figure>
        <LedMeter levels={rmsL} min={-60} max={0} segments={14} peakHold {active} />
        <figcaption>LedMeter</figcaption>
      </figure>
      <figure>
        <LedMeter levels={[rmsL, rmsR]} min={-60} max={0} segments={14} style="--width: 70px" {active} />
        <figcaption>stereo</figcaption>
      </figure>
      <figure>
        <LedMeter levels={rmsL} min={-60} max={0} segments={16} orientation="horizontal" tone="blue" {active} />
        <figcaption>row, one hue</figcaption>
      </figure>
      <figure>
        <LedMeter levels={ledLevels} segments={10} style="--width: 260px; --length: 130px" peakHold {active} />
        <figcaption>grid / bands</figcaption>
      </figure>
    </div>
    <div class="row top">
      <figure>
        <GainReductionMeter reductionDb={reduction} hue="orange" showValue {active} style="--length: 140px" />
        <figcaption>GR, vertical</figcaption>
      </figure>
      <figure>
        <GainReductionMeter reductionDb={reduction} hue="red" orientation="horizontal" showValue {active} style="--length: 180px" />
        <figcaption>GR, horizontal</figcaption>
      </figure>
      <figure>
        <Gauge value={rmsL} min={-60} max={0} warnAt={-18} dangerAt={-6} sweetSpot={[-26, -14]} ariaLabel="Mic input" />
        <figcaption>Gauge with sweet spot</figcaption>
      </figure>
      <figure class="donuts">
        <DonutRing value={reduction} max={24} hue="red" ariaLabel="Reduction">{#snippet children(norm: number)}{Math.round(norm * 100)}{/snippet}</DonutRing>
        <DonutRing value={shortLufs + 40} max={40} hue="green" size="80px" thickness={10} />
        <DonutRing value={mix} hue="purple" size="64px" thickness={14} />
        <figcaption>DonutRing</figcaption>
      </figure>
    </div>
    <figure class="wide">
      <LoudnessBar shortTermLufs={shortLufs} momentaryLufs={momentaryLufs} target={-16} tolerance={1} shortLabel="S" momentaryLabel="M" ariaLabel="Loudness" {active} />
      <figcaption>LoudnessBar, target -16 +/- 1</figcaption>
    </figure>
  </section>

  <!-- ============================================================ VISUALISERS -->
  <section>
    <h2>Visualisers</h2>
    <div class="grid2">
      <figure>
        <SpectrumBars bands={spectrumOut} compare={spectrumIn} axis hue="accent" compareHue="blue" {active} formatHz={(hz: number) => (hz >= 1000 ? `${hz / 1000}k` : String(hz))} />
        <figcaption>SpectrumBars, bars, output over input</figcaption>
      </figure>
      <figure>
        <SpectrumBars bands={spectrumOut} compare={spectrumIn} variant="curve" axis hue="green" compareHue="purple" {active} formatHz={(hz: number) => (hz >= 1000 ? `${hz / 1000}k` : String(hz))} />
        <figcaption>SpectrumBars, curve</figcaption>
      </figure>
    </div>
    <div class="lanes">
      <WaveformScope bind:this={scopes.voice} hue="purple" {active} />
      <WaveformScope bind:this={scopes.mint} hue="green" {active} />
      <WaveformScope bind:this={scopes.music} hue="yellow" {active} />
      <WaveformScope bind:this={scopes.dark} hue="accent" tone="sunken" {active} />
    </div>
    <p class="note">WaveformScope lanes: 100 buckets per second pushed through <code>push(min, max)</code>.</p>
  </section>

  <!-- ============================================================ EQ -->
  <section>
    <h2>EqGraph</h2>
    <p class="note">
      Drag nodes (x = frequency, y = gain; high-pass and notch: y = Q), wheel = Q, double-click resets, Tab / arrows / PageUp / PageDown,
      right-click for a context callback. {contextNote}
    </p>
    <EqGraph
      {bands}
      {curve}
      spectrum={spectrumOut}
      bind:selectedId={selectedBand}
      ariaLabel="Equaliser"
      bandLabel={(band: EqBand) => `Band ${band.id}`}
      formatHz={(hz: number) => (hz >= 1000 ? `${hz / 1000}k` : String(hz))}
      format={(band: EqBand) => `${band.frequencyHz.toFixed(0)} Hz  ${band.gainDb.toFixed(1)} dB  Q ${band.q.toFixed(2)}`}
      {active}
      onbandchange={applyBandPatch}
      onbandcommit={(event: { id: string }) => (contextNote = `commit ${event.id}`)}
      onbandcontext={(event: { id: string }) => (contextNote = `context menu on ${event.id}`)}
      style="--height: 300px"
    />
  </section>

  <!-- ============================================================ SORTABLE -->
  <section>
    <h2>SortableStrip</h2>
    <p class="note">Drag a card, or focus one and use Space, arrows, Space / Enter, Escape. Input and Output are fixed. Announcement: <code>{announcement}</code></p>
    <SortableStrip
      items={horizontalItems}
      ariaLabel="Processing chain"
      itemLabel={(entry: SortableItem) => MODULE_INFO[entry.id].name}
      {announce}
      onreorder={(order: string[]) => (horizontalItems = applyOrder(horizontalItems, order))}
    >
      {#snippet item(entry: SortableItem, state: { index: number; dragging: boolean })}
        <div class="module" style="--m: var(--{MODULE_INFO[entry.id].hue}); --m-deep: var(--{MODULE_INFO[entry.id].hue}-deep); --on-m: var(--on-{MODULE_INFO[entry.id].hue})">
          <span class="module-index">{state.index + 1}</span>
          <strong>{MODULE_INFO[entry.id].name}</strong>
          <Knob value={50} min={0} max={100} size="sm" hue={MODULE_INFO[entry.id].hue} ariaLabel={MODULE_INFO[entry.id].name} showReadout={false} />
        </div>
      {/snippet}
    </SortableStrip>

    <div class="spacer"></div>
    <SortableStrip
      items={verticalItems}
      orientation="vertical"
      handle
      gap="var(--s-2)"
      ariaLabel="Vertical chain"
      itemLabel={(entry: SortableItem) => MODULE_INFO[entry.id].name}
      {announce}
      onreorder={(order: string[]) => (verticalItems = applyOrder(verticalItems, order))}
      style="width: 260px"
    >
      {#snippet item(entry: SortableItem)}
        <div class="module row-module" style="--m: var(--{MODULE_INFO[entry.id].hue}); --m-deep: var(--{MODULE_INFO[entry.id].hue}-deep); --on-m: var(--on-{MODULE_INFO[entry.id].hue})">
          <button type="button" class="handle" data-sortable-handle aria-label={`Move ${MODULE_INFO[entry.id].name}`}>
            <span></span><span></span><span></span>
          </button>
          <strong>{MODULE_INFO[entry.id].name}</strong>
        </div>
      {/snippet}
    </SortableStrip>
  </section>

  <!-- ============================================================ MODULE PANEL & CONTROLS -->
  <section>
    <h2>Module panel &amp; controls</h2>
    <p class="note">Composing <code>CardTile</code>, <code>ModulePanel</code>, <code>ItemPicker</code>, and <code>Knob</code> across <code>$lib/ui</code> and <code>$lib/ui/audio</code>.</p>
    <div class="module-showcase">
      <CardGrid items={demoModules} label="Effect modules">
        {#snippet item(entry)}
          <CardTile
            name={entry.name}
            icon={entry.icon}
            hue={entry.hue}
            selected={selectedModule.id === entry.id}
            muted={!entry.enabled}
            onclick={() => (selectedModuleId = entry.id)}
          >
            {#snippet trailing()}
              <Toggle
                size="sm"
                hue="ink"
                checked={entry.enabled}
                aria-label="Enable {entry.name}"
                onchange={(next) => setDemoModuleEnabled(entry.id, next)}
              />
            {/snippet}
          </CardTile>
        {/snippet}
      </CardGrid>

      <ModulePanel
        title={selectedModule.name}
        icon={selectedModule.icon}
        hue={selectedModule.hue}
        muted={!selectedModule.enabled}
      >
        {#snippet badge()}
          {#if !selectedModule.enabled}<Badge hue="ink" size="sm">Bypassed</Badge>{/if}
        {/snippet}
        {#snippet actions()}
          <IconButton icon="refresh" variant="solid" hue="ink" size="sm" label="Reset {selectedModule.name}" onclick={resetSelectedModule} />
          <Toggle
            size="sm"
            hue="ink"
            checked={selectedModule.enabled}
            aria-label="Enable {selectedModule.name}"
            onchange={(next) => setDemoModuleEnabled(selectedModule.id, next)}
          />
        {/snippet}

        <div class="panel-controls">
          {#if selectedModule.id === "ir"}
            <div class="picker-col">
              <ItemPicker
                value={irSelected}
                items={irItems}
                placeholder="Choose impulse response"
                noneLabel="None"
                addLabel="Add impulse response"
                label="Impulse response"
                replaceLabel="Replace IR"
                removeLabel="Remove IR"
                removeItemLabel={(item) => `Delete ${item.label}`}
                hue={selectedModule.hue}
                onchange={(next) => (irSelected = next)}
                onadd={addDemoIr}
                onreplace={replaceDemoIr}
                onremove={removeDemoIr}
              />
            </div>
            <Knob bind:value={irPreDelay} min={0} max={100} step={1} hue={selectedModule.hue} label="Pre-delay" format={(v: number) => `${v.toFixed(0)} ms`} defaultValue={12} />
            <Knob bind:value={irMix} min={0} max={100} step={1} hue={selectedModule.hue} label="Mix" format={formatPercent} defaultValue={35} />
          {:else if selectedModule.id === "delay"}
            <Knob bind:value={delayTime} min={20} max={1000} step={5} hue={selectedModule.hue} label="Time" format={(v: number) => `${v.toFixed(0)} ms`} defaultValue={240} />
            <Knob bind:value={delayFeedback} min={0} max={90} step={1} hue={selectedModule.hue} label="Feedback" format={formatPercent} defaultValue={30} />
          {:else}
            <Knob bind:value={pitchSemi} min={-12} max={12} step={0.5} bipolar hue={selectedModule.hue} label="Pitch" format={(v: number) => `${v > 0 ? "+" : ""}${v.toFixed(1)} st`} defaultValue={0} />
            <Knob bind:value={pitchFormant} min={-12} max={12} step={0.5} bipolar hue={selectedModule.hue} label="Formant" format={(v: number) => `${v > 0 ? "+" : ""}${v.toFixed(1)} st`} defaultValue={0} />
          {/if}
        </div>
      </ModulePanel>
    </div>
  </section>
</div>

<style>
  :global(html) {
    background: var(--bg);
  }
  :global(body) {
    margin: 0;
    background: var(--bg);
    color: var(--ink);
    font-family: var(--font-body);
    font-size: var(--fs-md);
  }

  .page {
    max-width: 1200px;
    margin: 0 auto;
    padding: 0 var(--s-5) var(--s-8);
  }

  .toolbar {
    position: sticky;
    top: 0;
    z-index: 20;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-3);
    padding: var(--s-3) 0;
    background: var(--bg);
    box-shadow: 0 var(--lift-1) 0 var(--shadow-color);
  }
  h1,
  h2 {
    margin: 0;
    font-family: var(--font-display);
    font-stretch: var(--display-stretch);
    letter-spacing: var(--display-tracking);
    text-transform: uppercase;
  }
  h1 {
    font-size: var(--fs-xl);
    margin-right: auto;
  }
  h2 {
    font-size: var(--fs-2xl);
    margin-bottom: var(--s-2);
  }
  section {
    margin-top: var(--s-7);
  }
  .note {
    margin: 0 0 var(--s-4);
    color: var(--ink-soft);
    max-width: 80ch;
  }
  code {
    font-family: var(--font-mono);
    background: var(--surface);
    padding: 1px var(--s-1);
    border-radius: var(--r-xs);
  }

  .group {
    display: flex;
    gap: var(--s-1);
    background: var(--surface);
    padding: var(--s-1);
    border-radius: var(--r-pill);
  }
  .group button {
    font: inherit;
    font-size: var(--fs-sm);
    color: var(--ink);
    background: transparent;
    border: 0;
    border-radius: var(--r-pill);
    padding: var(--s-1) var(--s-3);
    min-height: 32px;
    cursor: pointer;
  }
  .group button.on {
    background: var(--accent);
    color: var(--on-accent);
    box-shadow: 0 var(--lift-1) 0 var(--accent-deep);
  }
  .group button:focus-visible {
    outline: none;
    box-shadow: var(--focus-ring);
  }
  .check {
    display: inline-flex;
    gap: var(--s-2);
    align-items: center;
    font-size: var(--fs-sm);
    color: var(--ink-soft);
  }

  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-6);
    margin-bottom: var(--s-5);
  }
  .row.top {
    align-items: flex-start;
  }
  .stack {
    display: flex;
    flex-direction: column;
    gap: var(--s-5);
  }
  figure {
    margin: 0;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: var(--s-2);
  }
  figcaption {
    font-size: var(--fs-xs);
    color: var(--ink-soft);
    max-width: 22ch;
  }
  .wide figcaption {
    max-width: none;
  }
  .donuts {
    display: grid;
    grid-template-columns: repeat(3, auto);
    align-items: center;
    gap: var(--s-4);
  }
  .donuts figcaption {
    grid-column: 1 / -1;
  }
  .grid2 {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(360px, 1fr));
    gap: var(--s-5);
  }
  .grid2 figure {
    align-items: stretch;
  }
  .grid2 figcaption {
    max-width: none;
  }
  .lanes {
    display: grid;
    gap: var(--s-2);
    margin-top: var(--s-5);
  }
  .spacer {
    height: var(--s-6);
  }

  .module {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: var(--s-2);
    min-width: 108px;
    padding: var(--s-3);
    border-radius: var(--r-md);
    background: var(--m);
    color: var(--on-m);
    box-shadow: 0 var(--lift-2) 0 var(--m-deep);
    font-family: var(--font-display);
    font-stretch: var(--display-stretch);
    text-transform: uppercase;
    letter-spacing: var(--display-tracking);
  }
  .module-index {
    font-family: var(--font-mono);
    font-size: var(--fs-xs);
    opacity: 0.8;
  }
  .row-module {
    flex-direction: row;
    gap: var(--s-3);
  }
  .handle {
    display: grid;
    gap: 3px;
    padding: var(--s-2);
    min-width: 32px;
    min-height: 32px;
    align-content: center;
    justify-items: center;
    border: 0;
    border-radius: var(--r-sm);
    background: var(--m-deep);
  }
  .handle span {
    display: block;
    width: 16px;
    height: 3px;
    border-radius: var(--r-pill);
    background: var(--on-m);
  }
  .handle:focus-visible {
    outline: none;
    box-shadow: var(--focus-ring);
  }

  .module-showcase {
    display: grid;
    gap: var(--s-4);
  }

  .panel-controls {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-5);
    min-inline-size: 0;
  }

  .picker-col {
    flex: 1 1 260px;
    min-inline-size: 0;
    max-width: 420px;
  }
</style>
