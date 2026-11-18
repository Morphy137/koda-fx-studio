<script lang="ts">
  // Device: pick the microphone, the virtual cable and the monitoring output (all "Automatic" by
  // default), see which microphone is in use, set the input gain by watching the gauge, and unfold the
  // diagnostics when something needs explaining.
  import { engine } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import PageHeader from "$lib/shell/PageHeader.svelte";
  import { IconButton, staggerIn } from "$lib/ui";
  import DeviceCard from "./DeviceCard.svelte";
  import Diagnostics from "./Diagnostics.svelte";
  import GainCard from "./GainCard.svelte";
  import ControlsTest from "./ControlsTest.svelte";
  import DeviceInfo from "./DeviceInfo.svelte";
  import MicCard from "./MicCard.svelte";

  let refreshing = $state(false);

  const settings = $derived(engine.settings);
  /** The cable choice lists the render devices; the monitor never offers the cable itself. */
  const monitorDevices = $derived(engine.renderDevices.filter((device) => device.kind !== "virtual_cable"));

  async function refresh() {
    refreshing = true;
    await engine.refreshDevices();
    refreshing = false;
  }
</script>

<div class="device">
  <PageHeader title={t("nav.device")} icon="usb" hue="green">
    {#snippet actions()}
      <IconButton icon="refresh" label={t("audio.devices.refresh")} loading={refreshing} onclick={refresh} />
    {/snippet}
  </PageHeader>

  <div class="cards">
    <div use:staggerIn={{ index: 0 }}>
      <DeviceCard
        label={t("audio.devices.microphone")}
        icon="microphone"
        hue="orange"
        devices={engine.captureDevices}
        value={settings.capture_device_id}
        mode={engine.captureMode}
        onchange={(id) => void engine.selectDevice("capture_device_id", id)}
      />
    </div>
    <div use:staggerIn={{ index: 1 }}>
      <DeviceCard
        label={t("audio.devices.cable")}
        icon="usb"
        hue="blue"
        devices={engine.renderDevices}
        value={settings.cable_device_id}
        mode={engine.cableMode}
        onchange={(id) => void engine.selectDevice("cable_device_id", id)}
      />
    </div>
    <div use:staggerIn={{ index: 2 }}>
      <DeviceCard
        label={t("audio.devices.monitor")}
        icon="headphones"
        hue="purple"
        devices={monitorDevices}
        value={settings.monitor_device_id}
        mode={engine.monitorMode}
        onchange={(id) => void engine.selectDevice("monitor_device_id", id)}
      />
    </div>
  </div>

  <div class="status">
    <div use:staggerIn={{ index: 3 }}><MicCard /></div>
    <div use:staggerIn={{ index: 4 }}><GainCard /></div>
  </div>

  <div class="status even">
    <div use:staggerIn={{ index: 5 }}><DeviceInfo /></div>
    <div use:staggerIn={{ index: 6 }}><ControlsTest /></div>
  </div>

  <div use:staggerIn={{ index: 7 }}><Diagnostics /></div>
</div>

<style>
  .device {
    display: grid;
    gap: var(--s-5);
  }

  .cards {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(230px, 1fr));
    gap: var(--s-4);
  }

  .cards > div,
  .status > div {
    min-width: 0;
  }

  .status {
    display: grid;
    grid-template-columns: minmax(0, 5fr) minmax(0, 7fr);
    gap: var(--s-4);
    align-items: start;
  }

  .status.even {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }

  @media (max-width: 860px) {
    .status,
    .status.even {
      grid-template-columns: minmax(0, 1fr);
    }
  }
</style>
