<script lang="ts">
  // Device: pick the microphone, the virtual cable and the monitoring output (all "Automatic" by
  // default), see which microphone is in use, set the input gain by watching the gauge, and unfold the
  // diagnostics when something needs explaining. The detail sections stay folded until asked for.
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

  <div class="cards" data-tour="devices">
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

  <div use:staggerIn={{ index: 3 }}><MicCard /></div>
  <div use:staggerIn={{ index: 4 }}><GainCard /></div>

  <div class="folds">
    <div use:staggerIn={{ index: 5 }}><DeviceInfo /></div>
    <div use:staggerIn={{ index: 6 }}><ControlsTest /></div>
    <div use:staggerIn={{ index: 7 }}><Diagnostics /></div>
  </div>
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
  .folds > div {
    min-width: 0;
  }

  /* The three selector cards share one height whatever their badges. */
  .cards > div {
    display: grid;
  }

  /* The folded sections: two side by side, the last one across the full width; each grows only when opened. */
  .folds {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: var(--s-4);
    align-items: start;
  }

  .folds > div:last-child {
    grid-column: 1 / -1;
  }

  @media (max-width: 760px) {
    .folds {
      grid-template-columns: minmax(0, 1fr);
    }
  }
</style>
