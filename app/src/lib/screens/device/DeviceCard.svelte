<script lang="ts">
  // One device choice as a card: a coloured icon block, the custom Select (first option
  // "Automatic") and a badge for the kind of the chosen device and the mode of its stream.
  import type { AudioDevice, StreamMode } from "$lib/audio";
  import { cableModeLabel } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Badge, Icon, Panel, Select, hueStyle, type Hue, type IconName, type SelectOption } from "$lib/ui";

  interface Props {
    label: string;
    icon: IconName;
    hue: Hue;
    devices: AudioDevice[];
    /** The chosen device id; null means automatic. */
    value: string | null;
    /** Mode of the stream currently open on this device, if one is. */
    mode?: StreamMode | null;
    onchange: (deviceId: string | null) => void;
  }

  const AUTOMATIC = "";
  const ICON_SIZE = 30;
  const KIND_ICONS: Record<string, IconName> = { microphone: "microphone", virtual_cable: "usb" };

  let { label, icon, hue, devices, value, mode = null, onchange }: Props = $props();

  function deviceIcon(device: AudioDevice): IconName {
    return KIND_ICONS[device.kind] ?? (device.flow === "capture" ? "microphone" : "volume");
  }

  function translated(key: string): string | null {
    const text = t(key);
    return text === key ? null : text;
  }

  /** The known model when there is one ("Fifine K688"), else the generic kind. */
  function kindLabel(device: AudioDevice): string {
    return (
      (device.profile && translated(`device.profile.${device.profile}`)) ??
      translated(`device.kind.${device.kind}`) ??
      t("device.kind.other")
    );
  }

  const options = $derived<SelectOption[]>([
    { value: AUTOMATIC, label: t("audio.devices.automatic"), icon: "wand" },
    ...devices.map((device) => ({
      value: device.id,
      label: device.is_default ? `${device.name} ${t("audio.devices.default_suffix")}` : device.name,
      icon: deviceIcon(device),
      description: kindLabel(device),
    })),
  ]);

  const chosen = $derived(devices.find((device) => device.id === value) ?? null);
</script>

<Panel padding="lg" aria-label={label}>
  <div class="stack">
    <div class="head">
      <span class="block" style={hueStyle(hue)} aria-hidden="true"><Icon name={icon} size={ICON_SIZE} /></span>
      <h3 class="display">{label}</h3>
    </div>
    <Select
      {options}
      {hue}
      value={value ?? AUTOMATIC}
      aria-label={label}
      onchange={(next) => onchange(next === AUTOMATIC ? null : next)}
    />
    <div class="badges">
      {#if chosen}
        <Badge hue={hue} variant="soft" icon={deviceIcon(chosen)}>{kindLabel(chosen)}</Badge>
      {:else}
        <Badge hue="neutral" variant="soft" icon="wand">{t("audio.devices.automatic")}</Badge>
      {/if}
      {#if mode}
        <Badge hue={mode === "exclusive" ? "ok" : "neutral"} variant="soft" icon={mode === "exclusive" ? "lock" : "volume"}>
          {cableModeLabel(mode)}
        </Badge>
      {/if}
    </div>
  </div>
</Panel>

<style>
  .stack {
    display: grid;
    gap: var(--s-4);
    align-content: start;
  }

  .head {
    display: flex;
    align-items: center;
    gap: var(--s-3);
  }

  .block {
    display: grid;
    flex: none;
    place-items: center;
    width: 52px;
    height: 52px;
    border-radius: var(--r-lg);
    background: var(--c);
    color: var(--on-c);
    box-shadow: 0 var(--lift-2) 0 var(--c-deep);
    transform: rotate(-4deg);
  }

  .badges {
    display: flex;
    flex-wrap: wrap;
    gap: var(--s-2);
    min-height: 28px;
  }
</style>
