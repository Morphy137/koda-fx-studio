<script lang="ts">
  import Button from "$lib/ui/primitives/Button.svelte";
  import ContextMenu from "$lib/ui/primitives/ContextMenu.svelte";
  import Drawer from "$lib/ui/primitives/Drawer.svelte";
  import IconButton from "$lib/ui/primitives/IconButton.svelte";
  import ItemPicker, { type ItemPickerOption } from "$lib/ui/primitives/ItemPicker.svelte";
  import Menu from "$lib/ui/primitives/Menu.svelte";
  import Modal from "$lib/ui/primitives/Modal.svelte";
  import Panel from "$lib/ui/primitives/Panel.svelte";
  import Popover from "$lib/ui/primitives/Popover.svelte";
  import Select, { type SelectOption } from "$lib/ui/primitives/Select.svelte";
  import Slider from "$lib/ui/primitives/Slider.svelte";
  import TextField from "$lib/ui/primitives/TextField.svelte";
  import Tooltip from "$lib/ui/primitives/Tooltip.svelte";
  import { confirmDialog } from "$lib/ui/primitives/confirm.svelte";
  import type { MenuItem } from "$lib/ui/primitives/menu-types";
  import { toast } from "$lib/ui/toast/toast.svelte";

  const devices: SelectOption[] = [
    { value: "k688", label: "Fifine K688", icon: "microphone", group: "Capture" },
    { value: "line", label: "Line in", icon: "usb", group: "Capture" },
    { value: "off", label: "Unavailable mic", icon: "microphone-off", group: "Capture", disabled: true },
    { value: "hp", label: "Headphones", icon: "headphones", group: "Monitor" },
    { value: "spk", label: "Speakers", icon: "volume", group: "Monitor" },
  ];
  const swatches: SelectOption[] = [
    { value: "red", label: "Red", swatch: "var(--red)" },
    { value: "green", label: "Green", swatch: "var(--green)", description: "Fresh" },
    { value: "blue", label: "Blue", swatch: "var(--blue)" },
    { value: "purple", label: "Purple", swatch: "var(--purple)" },
  ];
  const many: SelectOption[] = Array.from({ length: 30 }, (_, i) => ({ value: `p${i}`, label: `Preset ${i + 1}` }));

  let device = $state<string | null>("k688");
  let colour = $state<string | null>(null);
  let preset = $state<string | null>("p3");

  let menuOpen = $state(false);
  let menuButton = $state<HTMLElement | null>(null);
  let edgeOpen = $state(false);
  let edgeButton = $state<HTMLElement | null>(null);
  let showGrid = $state(true);
  let quality = $state("high");
  let lastAction = $state("none");

  const menuItems = $derived<MenuItem[]>([
    { id: "new", label: "New preset", icon: "plus", shortcut: "Ctrl+N", onselect: () => (lastAction = "new") },
    { id: "open", label: "Open…", icon: "folder-open", shortcut: "Ctrl+O", onselect: () => (lastAction = "open") },
    { id: "save", label: "Save", icon: "save", disabled: true },
    { kind: "separator" },
    { kind: "heading", label: "View" },
    { kind: "checkbox", id: "grid", label: "Show grid", checked: showGrid, keepOpen: true, onselect: (v) => (showGrid = v) },
    { kind: "radio", id: "q-high", label: "High quality", checked: quality === "high", keepOpen: true, onselect: () => (quality = "high") },
    { kind: "radio", id: "q-low", label: "Low quality", checked: quality === "low", keepOpen: true, onselect: () => (quality = "low") },
    { kind: "separator" },
    {
      kind: "submenu",
      id: "export",
      label: "Export as",
      icon: "export",
      items: [
        { id: "wav", label: "WAV", onselect: () => (lastAction = "wav") },
        { id: "json", label: "JSON preset", onselect: () => (lastAction = "json") },
        {
          kind: "submenu",
          id: "more",
          label: "More formats",
          items: [{ id: "flac", label: "FLAC", onselect: () => (lastAction = "flac") }],
        },
      ],
    },
    { id: "delete", label: "Delete", icon: "trash", danger: true, shortcut: "Del", onselect: () => (lastAction = "delete") },
  ]);

  let popoverOpen = $state(false);
  let popoverButton = $state<HTMLElement | null>(null);
  let arrowOpen = $state(false);
  let arrowButton = $state<HTMLElement | null>(null);
  let modalOpen = $state(false);
  let nestedOpen = $state(false);
  let drawerOpen = $state(false);
  let leftDrawerOpen = $state(false);
  let confirmResult = $state("–");
  let volume = $state(60);

  let pickerItems = $state<ItemPickerOption[]>([
    {
      value: "cathedral-long",
      label: "Grand_Cathedral_Impulse_Response_48kHz_24bit_Stereo_Wet_Master_Long_Filename_Test.wav",
      meta: "3.8 s",
    },
    { value: "missing-room", label: "Old_Basement_Missing.wav", badge: "Missing", badgeHue: "danger" },
    { value: "plate", label: "Studio_Plate_Warm.wav", meta: "1.6 s" },
    { value: "chamber", label: "Warm_Wood_Chamber.wav", meta: "1.2 s" },
    { value: "booth", label: "Small_Vocal_Booth.wav", meta: "0.4 s" },
    { value: "spring", label: "Vintage_Spring_Tank.wav", meta: "1.9 s" },
    { value: "tile", label: "Tiled_Hallway.wav", meta: "0.9 s" },
    { value: "club", label: "Small_Club_Room.wav", meta: "0.8 s" },
    { value: "church", label: "Bright_Stone_Church.wav", meta: "2.9 s" },
    { value: "stage", label: "Concert_Stage_Close.wav", meta: "2.1 s" },
    { value: "tunnel", label: "Subway_Concrete_Tunnel.wav", meta: "3.2 s" },
    { value: "gym", label: "School_Gymnasium.wav", meta: "2.5 s" },
    { value: "foil", label: "Gold_Foil_Plate.wav", meta: "1.4 s" },
  ]);
  let pickerValue = $state<string | null>("cathedral-long");
  let pickerCounter = 1;
  let pickerStatus = $state("selected cathedral-long");

  let emptyPickerItems = $state<ItemPickerOption[]>([]);
  let emptyPickerValue = $state<string | null>(null);
  let emptyCounter = 1;

  function addPickerItem() {
    const num = pickerCounter++;
    const id = `custom-${num}`;
    pickerItems = [...pickerItems, { value: id, label: `Imported_Impulse_${num}.wav`, meta: "1.1 s" }];
    pickerValue = id;
    pickerStatus = `added ${id}`;
  }

  function replacePickerItem(id: string) {
    pickerItems = pickerItems.map((item) =>
      item.value === id
        ? { value: id, label: `Replaced_${item.label.replace(/^Replaced_/, "")}`, meta: "1.5 s" }
        : item,
    );
    pickerStatus = `replaced ${id}`;
  }

  function removePickerItem(id: string) {
    pickerItems = pickerItems.filter((item) => item.value !== id);
    if (pickerValue === id) pickerValue = null;
    pickerStatus = `removed ${id}`;
  }

  function addEmptyPickerItem() {
    const num = emptyCounter++;
    const id = `empty-${num}`;
    emptyPickerItems = [...emptyPickerItems, { value: id, label: `First_Impulse_${num}.wav`, meta: "0.9 s" }];
    emptyPickerValue = id;
  }

  function removeEmptyPickerItem(id: string) {
    emptyPickerItems = emptyPickerItems.filter((item) => item.value !== id);
    if (emptyPickerValue === id) emptyPickerValue = null;
  }

  async function askDelete() {
    const confirmed = await confirmDialog({
      title: "Delete preset?",
      message: "This cannot be undone.",
      confirmLabel: "Delete",
      cancelLabel: "Cancel",
      danger: true,
    });
    confirmResult = confirmed ? "confirmed" : "cancelled";
  }

  toast.configure({ dismissLabel: "Dismiss", regionLabel: "Notifications" });
</script>

<Panel band="purple">
  {#snippet header()}Overlays{/snippet}
  <div class="g-grid">
    <div class="g-col">
      <p class="g-label">Select (grouped, icons, disabled option)</p>
      <Select bind:value={device} options={devices} aria-label="Device" />
      <p class="g-label">Swatches, placeholder</p>
      <Select bind:value={colour} options={swatches} placeholder="Pick a colour" aria-label="Colour" />
      <p class="g-label">Long list + typeahead</p>
      <Select bind:value={preset} options={many} aria-label="Preset" />
      <Select disabled options={many} placeholder="Disabled" aria-label="Disabled" />
      <Select invalid options={many} placeholder="Invalid" aria-label="Invalid" />
    </div>

    <div class="g-col">
      <p class="g-label">Menu (nested, checkable, radio, shortcuts)</p>
      <div class="g-row">
        <Button bind:ref={menuButton as HTMLButtonElement} variant="soft" iconEnd="chevron-down" onclick={() => (menuOpen = !menuOpen)}>
          Menu
        </Button>
        <Menu bind:open={menuOpen} anchor={menuButton} items={menuItems} label="File" />
      </div>
      <p class="text-soft">Last action: {lastAction}</p>
      <p class="g-label">Context menu (right-click, or focus + Shift+F10)</p>
      <ContextMenu items={menuItems} label="Context">
        <button type="button" class="context-target">Right-click me</button>
      </ContextMenu>
    </div>

    <div class="g-col">
      <p class="g-label">Popover</p>
      <div class="g-row">
        <Button bind:ref={popoverButton as HTMLButtonElement} hue="blue" onclick={() => (popoverOpen = !popoverOpen)}>Popover</Button>
        <Popover bind:open={popoverOpen} anchor={popoverButton} label="Volume">
          <div class="g-col" style="width: 240px">
            <p class="display-sm">Output volume</p>
            <Slider bind:value={volume} aria-label="Volume" format={(v) => `${v}%`} />
            <TextField placeholder="Focus lands inside" />
          </div>
        </Popover>
        <Button bind:ref={arrowButton as HTMLButtonElement} hue="green" onclick={() => (arrowOpen = !arrowOpen)}>With arrow</Button>
        <Popover bind:open={arrowOpen} anchor={arrowButton} placement="bottom" arrow label="Info">
          <p>Popover with a pointer.</p>
        </Popover>
      </div>
      <p class="g-label">Tooltips, four sides</p>
      <div class="g-row">
        {#each ["top", "bottom", "left", "right"] as const as side}
          <Tooltip text="Tooltip on the {side}" placement={side}><Button variant="soft" size="sm">{side}</Button></Tooltip>
        {/each}
        <IconButton icon="info" label="Icon button tooltip" />
      </div>
      <p class="g-label">Near the window edge (flips and shifts)</p>
      <div class="g-row" style="justify-content: flex-end">
        <Button bind:ref={edgeButton as HTMLButtonElement} variant="soft" icon="chevron-down" onclick={() => (edgeOpen = !edgeOpen)}>Edge menu</Button>
        <Menu bind:open={edgeOpen} anchor={edgeButton} items={menuItems} placement="bottom-start" />
      </div>
    </div>

    <div class="g-col">
      <p class="g-label">Modal, drawer, confirm</p>
      <div class="g-row">
        <Button onclick={() => (modalOpen = true)}>Modal</Button>
        <Button variant="soft" onclick={() => (drawerOpen = true)}>Drawer right</Button>
        <Button variant="soft" onclick={() => (leftDrawerOpen = true)}>Drawer left</Button>
        <Button hue="danger" onclick={askDelete}>Confirm</Button>
      </div>
      <p class="text-soft">Confirm result: {confirmResult}</p>
      <p class="g-label">Toasts</p>
      <div class="g-row">
        <Button hue="ok" size="sm" onclick={() => toast.ok("Preset saved")}>OK</Button>
        <Button hue="warn" size="sm" onclick={() => toast.warn("Input level is very low", { title: "Heads up" })}>Warn</Button>
        <Button hue="danger" size="sm" onclick={() => toast.danger("Stream failure: device removed", { duration: 0, action: { label: "Retry", onclick: () => toast.ok("Retrying") } })}>
          Sticky danger
        </Button>
        <Button hue="info" size="sm" onclick={() => toast.info("Soundboard folder was updated", { duration: 8000 })}>Info</Button>
        <Button variant="ghost" size="sm" onclick={() => toast.clear()}>Clear</Button>
      </div>
    </div>

    <div class="g-col" style="min-width: 0">
      <p class="g-label">ItemPicker (scrollable, sticky add, truncation, missing badge)</p>
      <ItemPicker
        value={pickerValue}
        items={pickerItems}
        placeholder="Choose impulse response"
        noneLabel="None"
        addLabel="Add impulse response"
        label="Impulse response"
        replaceLabel="Replace selected"
        removeLabel="Remove selected"
        removeItemLabel={(item) => `Delete ${item.label}`}
        hue="purple"
        onchange={(next) => {
          pickerValue = next;
          pickerStatus = `selected ${next ?? "none"}`;
        }}
        onadd={addPickerItem}
        onreplace={replacePickerItem}
        onremove={removePickerItem}
      />
      <p class="text-soft">State: {pickerStatus} ({pickerItems.length} items)</p>
      <p class="g-label">ItemPicker (starts empty)</p>
      <ItemPicker
        value={emptyPickerValue}
        items={emptyPickerItems}
        placeholder="No impulse files"
        noneLabel="None"
        addLabel="Add first file"
        label="Empty impulse response picker"
        replaceLabel="Replace"
        removeLabel="Remove"
        removeItemLabel={(item) => `Delete ${item.label}`}
        hue="green"
        onchange={(next) => (emptyPickerValue = next)}
        onadd={addEmptyPickerItem}
        onremove={removeEmptyPickerItem}
      />
    </div>
  </div>
</Panel>

<Modal bind:open={modalOpen} title="Edit preset" closeLabel="Close" hue="accent">
  <div class="g-col">
    <TextField label="Name" value="Podcast voice" />
    <p class="text-soft">Esc closes, Tab stays inside, focus returns to the button.</p>
    <Button variant="soft" onclick={() => (nestedOpen = true)}>Open another dialog</Button>
  </div>
  {#snippet footer()}
    <Button variant="soft" hue="neutral" onclick={() => (modalOpen = false)}>Cancel</Button>
    <Button onclick={() => (modalOpen = false)}>Save</Button>
  {/snippet}
</Modal>

<Modal bind:open={nestedOpen} title="Nested" size="sm" hue="purple" closeLabel="Close">
  <Select bind:value={device} options={devices} aria-label="Device in dialog" />
  <p class="text-soft">A Select opens above its modal.</p>
</Modal>

<Drawer bind:open={drawerOpen} title="Settings" closeLabel="Close" hue="blue">
  <div class="g-col">
    <p>Right side sheet. It slides in and out.</p>
    {#each Array.from({ length: 24 }, (_, i) => i) as index}
      <p class="text-soft">Row {index + 1}</p>
    {/each}
  </div>
  {#snippet footer()}<Button onclick={() => (drawerOpen = false)}>Done</Button>{/snippet}
</Drawer>

<Drawer bind:open={leftDrawerOpen} side="left" title="Navigation" closeLabel="Close" width="320px">
  <p>Left side sheet.</p>
</Drawer>

<style>
  .context-target {
    display: grid;
    place-items: center;
    min-height: 96px;
    border-radius: var(--r-lg);
    background: var(--sunken);
    color: var(--on-sunken);
    box-shadow: 0 var(--lift-2) 0 var(--shadow-color);
  }
</style>
