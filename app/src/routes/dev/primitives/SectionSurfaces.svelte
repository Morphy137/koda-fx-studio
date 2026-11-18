<script lang="ts">
  import Accordion from "$lib/ui/primitives/Accordion.svelte";
  import Button from "$lib/ui/primitives/Button.svelte";
  import Callout from "$lib/ui/primitives/Callout.svelte";
  import Collapsible from "$lib/ui/primitives/Collapsible.svelte";
  import Divider from "$lib/ui/primitives/Divider.svelte";
  import EmptyState from "$lib/ui/primitives/EmptyState.svelte";
  import Panel from "$lib/ui/primitives/Panel.svelte";
  import ProgressBar from "$lib/ui/primitives/ProgressBar.svelte";
  import ScrollArea from "$lib/ui/primitives/ScrollArea.svelte";
  import SidebarItem from "$lib/ui/primitives/SidebarItem.svelte";
  import Skeleton from "$lib/ui/primitives/Skeleton.svelte";
  import ThemePreviewCard from "$lib/ui/primitives/ThemePreviewCard.svelte";
  import { THEMES, appearance, setAppearance } from "$lib/ui/theme.svelte";
  import type { IconName } from "$lib/ui/icons/shapes";

  let progress = $state(62);
  let openA = $state(true);
  let accordion = $state(["gate"]);
  let nav = $state("home");
  let collapsed = $state(false);

  const navItems: { id: string; icon: IconName; label: string; badge?: number }[] = [
    { id: "home", icon: "home", label: "Home" },
    { id: "chain", icon: "sliders", label: "Voice chain" },
    { id: "fx", icon: "wand", label: "Effects", badge: 3 },
    { id: "pads", icon: "pads", label: "Soundboard" },
    { id: "mixer", icon: "faders", label: "Mixer" },
    { id: "device", icon: "usb", label: "Device" },
  ];

  const names: Record<string, string> = {
    "retro-cream": "Retro Cream",
    "midnight-mod": "Midnight Mod",
    "mint-soda": "Mint Soda",
    "sunset-tape": "Sunset Tape",
    "mono-ink": "Mono Ink",
  };
</script>

<Panel band="green">
  {#snippet header()}Surfaces and feedback{/snippet}
  <div class="g-grid">
    <div class="g-col">
      <p class="g-label">Panels</p>
      <Panel tone="surface-2" band="orange" padding="sm">
        {#snippet header()}Voice FX{/snippet}
        Surface block with a coloured header band.
        {#snippet footer()}<Button size="sm" variant="soft">Action</Button>{/snippet}
      </Panel>
      <Panel tone="red" padding="sm">Whole block in red.</Panel>
      <Panel tone="sunken" padding="sm">Sunken display panel.</Panel>
      <Panel interactive padding="sm" tabindex={0} role="button" aria-label="Interactive card">Interactive card (lifts)</Panel>
    </div>

    <div class="g-col">
      <p class="g-label">Callouts</p>
      <Callout variant="info" title="Heads up" pointer="bottom-start">Speech bubble in info colours.</Callout>
      <Callout variant="ok" title="Success!" pointer="bottom-end">Saved your preset.</Callout>
      <Callout variant="warn" title="Careful">Input level is low.</Callout>
      <Callout variant="danger" title="Error!" pointer="top-center">Device disconnected.</Callout>
    </div>

    <div class="g-col">
      <p class="g-label">Progress</p>
      <ProgressBar value={progress} showValue size="lg" label="Upload" />
      <ProgressBar value={31} hue="red" label="Red" />
      <ProgressBar value={79} hue="yellow" label="Yellow" />
      <ProgressBar value={50} hue="purple" size="sm" label="Small" />
      <ProgressBar indeterminate hue="blue" label="Loading" />
      <div class="g-row">
        <Button size="sm" variant="soft" onclick={() => (progress = Math.max(0, progress - 15))}>-15</Button>
        <Button size="sm" variant="soft" onclick={() => (progress = Math.min(100, progress + 15))}>+15</Button>
      </div>
      <p class="g-label">Skeleton</p>
      <div class="g-row">
        <Skeleton circle height="44px" />
        <div class="g-col" style="flex: 1">
          <Skeleton height="14px" width="70%" />
          <Skeleton height="14px" />
        </div>
      </div>
      <p class="g-label">Divider</p>
      <Divider />
      <div class="g-row" style="height: 32px"><span>A</span><Divider orientation="vertical" /><span>B</span></div>
    </div>

    <div class="g-col">
      <p class="g-label">Collapsible, accordion</p>
      <Collapsible bind:open={openA} variant="card">
        {#snippet trigger({ open })}<span class="display">{open ? "Open" : "Closed"} section</span>{/snippet}
        <p class="text-soft">Animated height through a grid track. Reduced motion collapses it.</p>
      </Collapsible>
      <Accordion
        bind:value={accordion}
        items={[
          { id: "gate", title: "Noise gate", icon: "noise-gate" },
          { id: "eq", title: "Equaliser", icon: "equalizer" },
          { id: "comp", title: "Compressor", icon: "compressor", disabled: true },
        ]}
      >
        {#snippet panel(item)}<p class="text-soft">Controls for {item.title}.</p>{/snippet}
      </Accordion>
      <p class="g-label">Scroll area</p>
      <ScrollArea maxHeight="120px" label="Log" class="g-box">
        <div class="g-col">
          {#each Array.from({ length: 20 }, (_, i) => i) as index}<p>Log line {index + 1}</p>{/each}
        </div>
      </ScrollArea>
    </div>

    <div class="g-col">
      <p class="g-label">Empty state</p>
      <EmptyState icon="pads" title="No sounds yet" description="Drop audio files here to build your soundboard.">
        {#snippet action()}<Button icon="import">Import</Button>{/snippet}
      </EmptyState>
    </div>

    <div class="g-col">
      <p class="g-label">Sidebar items</p>
      <Button size="sm" variant="soft" onclick={() => (collapsed = !collapsed)}>{collapsed ? "Expand" : "Collapse"}</Button>
      <div class="rail" class:narrow={collapsed}>
        {#each navItems as item (item.id)}
          <SidebarItem
            icon={item.icon}
            label={item.label}
            badge={item.badge}
            {collapsed}
            active={nav === item.id}
            onclick={() => (nav = item.id)}
          />
        {/each}
      </div>
    </div>
  </div>

  <p class="g-label" style="margin-top: var(--s-5)">Theme preview cards (each shows its own theme)</p>
  <div class="g-grid">
    {#each THEMES as id (id)}
      <ThemePreviewCard theme={id} accent={appearance.accent} label={names[id]} selected={appearance.theme === id} onclick={() => setAppearance({ theme: id })} />
    {/each}
  </div>
</Panel>

<style>
  .rail {
    display: grid;
    gap: var(--s-1);
    width: var(--sidebar-width-open);
    /* Same inline padding as the app's sidebar, which centres the icons when collapsed. */
    padding: var(--s-2) var(--s-3) var(--s-2) var(--s-2);
    border-radius: var(--r-xl);
    background: var(--bg);
    transition: width var(--dur-3) var(--ease-out);
  }

  .rail.narrow {
    width: var(--sidebar-width);
  }
</style>
