<script lang="ts">
  import Accordion from "$lib/ui/primitives/Accordion.svelte";
  import Badge from "$lib/ui/primitives/Badge.svelte";
  import Button from "$lib/ui/primitives/Button.svelte";
  import Callout from "$lib/ui/primitives/Callout.svelte";
  import CardGrid from "$lib/ui/primitives/CardGrid.svelte";
  import CardTile from "$lib/ui/primitives/CardTile.svelte";
  import CatalogCard from "$lib/ui/primitives/CatalogCard.svelte";
  import Collapsible from "$lib/ui/primitives/Collapsible.svelte";
  import Divider from "$lib/ui/primitives/Divider.svelte";
  import EmptyState from "$lib/ui/primitives/EmptyState.svelte";
  import IconButton from "$lib/ui/primitives/IconButton.svelte";
  import ModulePanel from "$lib/ui/primitives/ModulePanel.svelte";
  import Panel from "$lib/ui/primitives/Panel.svelte";
  import ProgressBar from "$lib/ui/primitives/ProgressBar.svelte";
  import ScrollArea from "$lib/ui/primitives/ScrollArea.svelte";
  import SidebarItem from "$lib/ui/primitives/SidebarItem.svelte";
  import Skeleton from "$lib/ui/primitives/Skeleton.svelte";
  import ThemePreviewCard from "$lib/ui/primitives/ThemePreviewCard.svelte";
  import Toggle from "$lib/ui/primitives/Toggle.svelte";
  import type { Hue } from "$lib/ui/hue";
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

  let activeStandard = $state("warm");
  let favoriteStandard = $state(true);

  const standardCards: { id: string; name: string; icon: IconName; hue: Hue; meta: string; modified?: boolean }[] = [
    { id: "warm", name: "Warm Podcast", icon: "microphone", hue: "accent", meta: "Built-in", modified: true },
    { id: "broadcast", name: "Studio Broadcast", icon: "sliders", hue: "blue", meta: "Custom" },
  ];

  let fxCards = $state<{ id: string; name: string; icon: IconName; hue: Hue; enabled: boolean }[]>([
    { id: "pitch", name: "Pitch & Formant", icon: "fx-pitch", hue: "purple", enabled: true },
    { id: "delay", name: "Echo Delay", icon: "fx-delay", hue: "blue", enabled: false },
    { id: "reverb", name: "Cathedral Convolution Reverb Long Title", icon: "fx-reverb", hue: "green", enabled: true },
    { id: "bitcrusher", name: "Bitcrusher", icon: "fx-bitcrusher", hue: "orange", enabled: false },
  ]);
  let selectedFx = $state<string[]>(["pitch", "delay"]);
  let panelActiveOn = $state(true);
  let panelMutedOn = $state(false);

  let catalogItems = $state<
    {
      id: string;
      name: string;
      icon: IconName;
      hue: Hue;
      subtitle: string;
      status?: string;
      used: boolean;
      favorite: boolean;
    }[]
  >([
    {
      id: "pitch",
      name: "Pitch & Formant",
      icon: "fx-pitch",
      hue: "purple",
      subtitle: "Shift voice pitch and vocal character",
      status: "40 ms",
      used: false,
      favorite: true,
    },
    {
      id: "delay",
      name: "Echo Delay",
      icon: "fx-delay",
      hue: "blue",
      subtitle: "Rhythmic repeats with feedback control",
      used: true,
      favorite: false,
    },
    {
      id: "reverb",
      name: "Convolution Reverb",
      icon: "fx-reverb",
      hue: "green",
      subtitle: "Realistic room acoustics from impulse files",
      status: "Instant",
      used: false,
      favorite: false,
    },
    {
      id: "bitcrusher",
      name: "Bitcrusher",
      icon: "fx-bitcrusher",
      hue: "orange",
      subtitle: "Lo-fi 8-bit crunch and sample reduction",
      used: false,
      favorite: false,
    },
  ]);
  let catalogSelected = $state("pitch");

  function toggleCatalogFavorite(id: string) {
    catalogItems = catalogItems.map((entry) =>
      entry.id === id ? { ...entry, favorite: !entry.favorite } : entry,
    );
  }

  function quickAddCatalog(id: string) {
    catalogItems = catalogItems.map((entry) =>
      entry.id === id ? { ...entry, used: true } : entry,
    );
    catalogSelected = id;
  }

  function toggleFxSelected(id: string) {
    selectedFx = selectedFx.includes(id) ? selectedFx.filter((entry) => entry !== id) : [...selectedFx, id];
  }

  function setFxEnabled(id: string, enabled: boolean) {
    fxCards = fxCards.map((entry) => (entry.id === id ? { ...entry, enabled } : entry));
  }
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

  <p class="g-label" style="margin-top: var(--s-5)">CardGrid &amp; CardTile (standard + selected ring on active &amp; muted effect tiles)</p>
  <div class="g-col">
    <CardGrid items={standardCards} label="Standard cards">
      {#snippet item(entry)}
        <CardTile
          name={entry.name}
          icon={entry.icon}
          hue={entry.hue}
          active={activeStandard === entry.id}
          favorite={entry.id === "warm" ? favoriteStandard : false}
          favoriteLabel="Toggle favorite"
          onToggleFavorite={entry.id === "warm" ? () => (favoriteStandard = !favoriteStandard) : undefined}
          modifiedLabel={entry.modified ? "Modified" : undefined}
          menuLabel="More options"
          onclick={() => (activeStandard = entry.id)}
        >
          {#snippet meta()}<span>{entry.meta}</span>{/snippet}
        </CardTile>
      {/snippet}
      {#snippet tail()}
        <CardTile quiet icon="plus" name="Save preset" onclick={() => (activeStandard = "warm")} />
      {/snippet}
    </CardGrid>

    <CardGrid items={fxCards} label="Effect tiles">
      {#snippet item(entry)}
        <CardTile
          name={entry.name}
          icon={entry.icon}
          hue={entry.hue}
          selected={selectedFx.includes(entry.id)}
          muted={!entry.enabled}
          onclick={() => toggleFxSelected(entry.id)}
        >
          {#snippet meta()}<span>{entry.enabled ? "Active" : "Bypassed"}</span>{/snippet}
          {#snippet trailing()}
            <Toggle
              size="sm"
              hue="ink"
              checked={entry.enabled}
              aria-label="Enable {entry.name}"
              onchange={(next) => setFxEnabled(entry.id, next)}
            />
          {/snippet}
        </CardTile>
      {/snippet}
    </CardGrid>
  </div>

  <p class="g-label" style="margin-top: var(--s-5)">CatalogCard (selection ring, used soft face, favourite &amp; quick-add)</p>
  <div class="catalog-row">
    {#each catalogItems as entry (entry.id)}
      <CatalogCard
        name={entry.name}
        icon={entry.icon}
        hue={entry.hue}
        subtitle={entry.subtitle}
        statusLabel={entry.used ? "In chain" : entry.status}
        selected={catalogSelected === entry.id}
        used={entry.used}
        favorite={entry.favorite}
        favoriteLabel={entry.favorite ? "Remove from favorites" : "Add to favorites"}
        onToggleFavorite={() => toggleCatalogFavorite(entry.id)}
        quickAddLabel="Quick add {entry.name}"
        onQuickAdd={() => quickAddCatalog(entry.id)}
        onclick={() => (catalogSelected = entry.id)}
      />
    {/each}
  </div>

  <p class="g-label" style="margin-top: var(--s-5)">ModulePanel (active, muted, subtitle &amp; footer)</p>
  <div class="panels-row">
    <ModulePanel title="Pitch & Formant" subtitle="Voice FX" icon="fx-pitch" hue="purple" muted={!panelActiveOn}>
      {#snippet badge()}
        {#if !panelActiveOn}<Badge hue="ink" size="sm">Bypassed</Badge>{/if}
      {/snippet}
      {#snippet actions()}
        <IconButton icon="info" variant="solid" hue="ink" size="sm" label="Module info" />
        <IconButton icon="refresh" variant="solid" hue="ink" size="sm" label="Reset module" />
        <Toggle size="sm" hue="ink" bind:checked={panelActiveOn} aria-label="Enable Pitch & Formant" />
      {/snippet}
      <p class="text-soft">Shared banded module editor surface. Controls remain inspectable when muted.</p>
      {#snippet footer()}
        <Button size="sm" hue="purple">Add to chain</Button>
        <Button size="sm" variant="soft" hue="neutral">Reset</Button>
      {/snippet}
    </ModulePanel>

    <ModulePanel
      title="Echo Delay With A Very Long Truncating Module Title"
      icon="fx-delay"
      hue="blue"
      muted={!panelMutedOn}
      headingLevel={2}
    >
      {#snippet badge()}
        {#if !panelMutedOn}<Badge hue="ink" size="sm">Bypassed</Badge>{/if}
      {/snippet}
      {#snippet actions()}
        <IconButton icon="refresh" variant="solid" hue="ink" size="sm" label="Reset delay" />
        <IconButton icon="trash" variant="solid" hue="ink" size="sm" label="Remove delay" />
        <Toggle size="sm" hue="ink" bind:checked={panelMutedOn} aria-label="Enable Echo Delay" />
      {/snippet}
      <p class="text-soft">Body dims smoothly when bypassed without blocking parameter edits.</p>
    </ModulePanel>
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

  .catalog-row {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
    gap: var(--s-3);
  }

  .panels-row {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(300px, 1fr));
    gap: var(--s-4);
    align-items: start;
  }
</style>
