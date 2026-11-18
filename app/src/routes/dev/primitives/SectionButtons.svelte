<script lang="ts">
  import Badge from "$lib/ui/primitives/Badge.svelte";
  import Button from "$lib/ui/primitives/Button.svelte";
  import Chip from "$lib/ui/primitives/Chip.svelte";
  import IconButton from "$lib/ui/primitives/IconButton.svelte";
  import Kbd from "$lib/ui/primitives/Kbd.svelte";
  import Panel from "$lib/ui/primitives/Panel.svelte";
  import Spinner from "$lib/ui/primitives/Spinner.svelte";
  import type { Hue } from "$lib/ui/hue";

  const HUES: Hue[] = ["accent", "red", "orange", "yellow", "green", "blue", "purple", "neutral", "ink"];

  let muted = $state(false);
  let selectedChip = $state(true);
  let chips = $state(["Gate", "EQ", "Compressor"]);
  let loading = $state(false);

  function fakeLoad() {
    loading = true;
    setTimeout(() => (loading = false), 1800);
  }
</script>

<Panel band="accent" tone="surface">
  {#snippet header()}Buttons{/snippet}
  <div class="g-col">
    <div>
      <p class="g-label">Solid, every hue</p>
      <div class="g-row">
        {#each HUES as hue}<Button {hue}>{hue}</Button>{/each}
      </div>
    </div>
    <div>
      <p class="g-label">Soft / ghost</p>
      <div class="g-row">
        {#each HUES.slice(0, 6) as hue}<Button {hue} variant="soft">{hue}</Button>{/each}
        {#each HUES.slice(0, 3) as hue}<Button {hue} variant="ghost">{hue}</Button>{/each}
      </div>
    </div>
    <div>
      <p class="g-label">Sizes, icons, states</p>
      <div class="g-row">
        <Button size="sm" icon="plus">Small</Button>
        <Button icon="save">Medium</Button>
        <Button size="lg" icon="export" iconEnd="chevron-right">Large</Button>
        <Button loading={loading} icon="refresh" onclick={fakeLoad}>{loading ? "Working" : "Click to load"}</Button>
        <Button disabled icon="lock">Disabled</Button>
        <Button variant="soft" disabled>Disabled soft</Button>
      </div>
    </div>
    <div>
      <p class="g-label">Transport</p>
      <div class="g-row">
        <Button variant="transport" hue="orange" icon="record" aria-label="Record" />
        <Button variant="transport" hue="green" icon="play" aria-label="Play" />
        <Button variant="transport" hue="blue" icon="stop" aria-label="Stop" />
        <Button variant="transport" hue="yellow" icon="pause" aria-label="Pause" />
        <Button variant="transport" hue="red" size="lg" icon="microphone" aria-label="Microphone" />
        <Button variant="transport" hue="purple" size="sm" icon="power" aria-label="Power" />
        <Button variant="transport" disabled icon="play" aria-label="Play (disabled)" />
      </div>
    </div>
    <div>
      <p class="g-label">Icon buttons (hover for tooltip)</p>
      <div class="g-row">
        <IconButton icon="gear" label="Settings" />
        <IconButton icon="gear" label="Gear" variant="solid" />
        <IconButton icon="trash" label="Delete" hue="danger" variant="solid" />
        <IconButton icon="copy" label="Copy" variant="ghost" />
        <IconButton icon={muted ? "microphone-off" : "microphone"} label="Mute" pressed={muted} hue="red" onclick={() => (muted = !muted)} />
        <IconButton icon="search" label="Small" size="sm" />
        <IconButton icon="more-horizontal" label="Large" size="lg" variant="solid" hue="ink" />
        <IconButton icon="lock" label="Disabled" disabled />
        <IconButton icon="refresh" label="Loading" loading />
      </div>
    </div>
    <div>
      <p class="g-label">Badges, chips, kbd, spinner</p>
      <div class="g-row">
        <Badge>New</Badge>
        <Badge hue="ok" icon="check">Live</Badge>
        <Badge hue="danger" dot>Clipping</Badge>
        <Badge hue="blue" variant="soft">Soft</Badge>
        <Badge hue="purple" size="sm">Small</Badge>
        <Chip bind:selected={selectedChip} selectable icon="check">Selectable</Chip>
        {#each chips as chip (chip)}
          <Chip removable removeLabel="Remove {chip}" hue="blue" onremove={() => (chips = chips.filter((c) => c !== chip))}>
            {chip}
          </Chip>
        {/each}
        <Chip disabled>Disabled</Chip>
        <span><Kbd>Ctrl</Kbd> + <Kbd>S</Kbd></span>
        <Spinner size={16} />
        <Spinner size={24} label="Loading" />
        <Spinner size={36} />
      </div>
    </div>
  </div>
</Panel>
