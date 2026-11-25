<script lang="ts">
  import Checkbox from "$lib/ui/primitives/Checkbox.svelte";
  import NumberField from "$lib/ui/primitives/NumberField.svelte";
  import Panel from "$lib/ui/primitives/Panel.svelte";
  import RadioGroup from "$lib/ui/primitives/RadioGroup.svelte";
  import SearchField from "$lib/ui/primitives/SearchField.svelte";
  import SegmentedControl from "$lib/ui/primitives/SegmentedControl.svelte";
  import Slider from "$lib/ui/primitives/Slider.svelte";
  import Tabs from "$lib/ui/primitives/Tabs.svelte";
  import TextField from "$lib/ui/primitives/TextField.svelte";
  import Toggle from "$lib/ui/primitives/Toggle.svelte";

  let toggleA = $state(true);
  let toggleB = $state(false);
  let checkA = $state(true);
  let checkB = $state(false);
  let indeterminate = $state(true);
  let radio = $state<string | null>("b");
  let segment = $state<string | null>("voice");
  let iconSegment = $state<string | null>("mixer");
  let tab = $state("gate");
  let edgeMin = $state(0);
  let edgeMax = $state(100);
  let gain = $state(-6);
  let mix = $state(40);
  let pan = $state(0);
  let attack = $state(12.5);
  let threshold = $state(-32);
  let name = $state("");
  let search = $state("");
  let lastSearch = $state("");

  const tabs = [
    { value: "gate", label: "Gate", icon: "noise-gate" as const },
    { value: "eq", label: "EQ", icon: "equalizer" as const, badge: 4 },
    { value: "comp", label: "Compressor", icon: "compressor" as const },
    { value: "limit", label: "Limiter", icon: "limiter" as const, disabled: true },
  ];
</script>

<Panel band="blue">
  {#snippet header()}Inputs{/snippet}
  <div class="g-grid">
    <div class="g-col">
      <p class="g-label">Toggle</p>
      <Toggle bind:checked={toggleA} label="Noise gate" />
      <Toggle bind:checked={toggleB} hue="green" label="Monitoring" />
      <Toggle checked hue="red" size="sm" label="Small" />
      <Toggle disabled label="Disabled" />
      <Toggle checked disabled label="Disabled on" />
    </div>
    <div class="g-col">
      <p class="g-label">Checkbox</p>
      <Checkbox bind:checked={checkA} label="Auto-start" />
      <Checkbox bind:checked={checkB} hue="blue" label="Start minimised" />
      <Checkbox bind:checked={checkB} bind:indeterminate hue="purple" label="Indeterminate" />
      <Checkbox disabled label="Disabled" />
      <Checkbox disabled checked label="Disabled checked" />
    </div>
    <div class="g-col">
      <p class="g-label">Radio group</p>
      <RadioGroup
        bind:value={radio}
        aria-label="Latency"
        options={[
          { value: "a", label: "Low latency", description: "Smaller buffers" },
          { value: "b", label: "Balanced" },
          { value: "c", label: "Safe", description: "Larger buffers" },
          { value: "d", label: "Disabled", disabled: true },
        ]}
      />
    </div>
  </div>
  <div class="g-col" style="margin-top: var(--s-5)">
    <div class="g-row">
      <div>
        <p class="g-label">Segmented control</p>
        <SegmentedControl
          bind:value={segment}
          aria-label="View"
          options={[
            { value: "voice", label: "Voice" },
            { value: "fx", label: "Effects" },
            { value: "pads", label: "Pads" },
            { value: "off", label: "Off", disabled: true },
          ]}
        />
      </div>
      <div>
        <p class="g-label">Icon only, blue</p>
        <SegmentedControl
          bind:value={iconSegment}
          hue="blue"
          iconOnly
          aria-label="Section"
          options={[
            { value: "mixer", label: "Mixer", icon: "faders" },
            { value: "pads", label: "Soundboard", icon: "pads" },
            { value: "eq", label: "Equaliser", icon: "equalizer" },
          ]}
        />
      </div>
      <div>
        <p class="g-label">Small, purple</p>
        <SegmentedControl
          size="sm"
          hue="purple"
          value="b"
          aria-label="Small"
          options={[
            { value: "a", label: "A" },
            { value: "b", label: "B" },
            { value: "c", label: "C" },
          ]}
        />
      </div>
    </div>
    <div>
      <p class="g-label">Tabs (arrow keys, Home / End)</p>
      <Tabs bind:value={tab} {tabs} hue="red" aria-label="Processing">
        {#snippet panel(current)}
          <p class="text-soft">Panel for <strong>{current}</strong> (tab is {tab}).</p>
        {/snippet}
      </Tabs>
    </div>
  </div>

  <div class="g-grid" style="margin-top: var(--s-5)">
    <div class="g-col">
      <p class="g-label">Slider (edge-clamped bubbles, active on hover/drag/focus, ticks, keyboard)</p>
      <div class="g-col" style="gap: var(--s-5); padding-top: var(--s-4)">
        <Slider bind:value={edgeMin} min={0} max={100} hue="blue" aria-label="Edge clamp min" bubble="always" format={(v) => `${v}% (min)`} defaultValue={0} />
        <Slider bind:value={edgeMax} min={0} max={100} hue="orange" aria-label="Edge clamp max" bubble="always" format={(v) => `${v}% (max)`} defaultValue={100} />
        <Slider bind:value={gain} min={-24} max={12} step={0.5} defaultValue={0} aria-label="Gain" bubble="always" format={(v) => `${v.toFixed(1)} dB`} ticks={6} />
        <Slider bind:value={mix} hue="green" bubble="active" aria-label="Mix (active bubble)" format={(v) => `${v}%`} ticks={[0, 25, 50, 75, 100]} defaultValue={50} />
        <Slider bind:value={pan} min={-50} max={50} hue="purple" bubble="active" aria-label="Pan (active bubble)" format={(v) => String(v)} defaultValue={0} />
        <Slider value={30} disabled aria-label="Disabled" />
      </div>
    </div>
    <div class="g-col">
      <p class="g-label">Number field (drag the value, type, steppers)</p>
      <NumberField bind:value={attack} min={0.1} max={100} step={0.1} unit="ms" incrementLabel="Increase" decrementLabel="Decrease" aria-label="Attack" hue="orange" />
      <NumberField bind:value={threshold} min={-60} max={0} unit="dB" incrementLabel="Increase" decrementLabel="Decrease" aria-label="Threshold" hue="blue" />
      <NumberField value={10} disabled unit="Hz" incrementLabel="Increase" decrementLabel="Decrease" aria-label="Disabled" />
    </div>
    <div class="g-col">
      <p class="g-label">Text field</p>
      <TextField bind:value={name} label="Preset name" placeholder="My voice" icon="pencil" clearable clearLabel="Clear" hint="Shown in the tray menu" />
      <TextField value="Too long!" label="Error state" error="The name is already used" icon="warning" />
      <TextField value="Read only" readonly icon="lock" />
      <TextField value="Disabled" disabled />
      <SearchField bind:value={search} label="Search presets" clearLabel="Clear search" placeholder="Search…" onsearch={(v) => (lastSearch = v)} />
      <p class="text-soft">Last search: {lastSearch || "–"}</p>
    </div>
  </div>
</Panel>
