<script lang="ts">
  // Read-only details of the active microphone, whatever its model: what the device and its driver
  // report, with "not reported" for anything missing, and a button that copies them.
  import { engine } from "$lib/audio";
  import { formatSampleRate, usbId } from "$lib/audio/device-info";
  import { deviceInfo } from "$lib/audio/device-info.svelte";
  import { t } from "$lib/i18n/index.svelte";
  import { IconButton, toast } from "$lib/ui";
  import DeviceSection from "./DeviceSection.svelte";

  interface Row {
    key: string;
    label: string;
    value: string | null;
    mono?: boolean;
  }

  const mic = $derived(engine.activeMic);
  const state = $derived(deviceInfo.state);

  $effect(() => {
    void deviceInfo.load(mic?.id ?? null);
  });

  const connectionLabel = (connection: string | null, bus: string | null): string | null => {
    if (connection === null) return null;
    const label = t(`device.info.connection_${connection}`);
    return connection === "other" && bus ? `${label} (${bus})` : label;
  };

  function formatLabel(rate: number | null, channels: number | null, bits: number | null): string | null {
    if (rate === null || channels === null) return null;
    const params = { rate: formatSampleRate(rate), channels, bits: bits ?? 0 };
    return t(bits ? "device.info.format_value" : "device.info.format_value_short", params);
  }

  const rows = $derived.by((): Row[] => {
    const info = state.status === "ready" ? state.info : null;
    return [
      { key: "name", label: t("device.info.name"), value: mic?.name ?? null },
      { key: "manufacturer", label: t("device.info.manufacturer"), value: info?.manufacturer ?? null },
      { key: "model", label: t("device.info.model"), value: info?.model ?? null },
      { key: "connection", label: t("device.info.connection"), value: connectionLabel(info?.connection ?? null, info?.bus ?? null) },
      { key: "usb_id", label: t("device.info.usb_id"), value: info ? usbId(info) : null, mono: true },
      { key: "serial", label: t("device.info.serial"), value: info?.serial ?? null, mono: true },
      { key: "firmware", label: t("device.info.firmware"), value: info?.firmware_revision ?? null, mono: true },
      {
        key: "format",
        label: t("device.info.format"),
        value: info ? formatLabel(info.sample_rate, info.channels, info.bits_per_sample) : null,
      },
      {
        key: "profile",
        label: t("device.info.profile"),
        value: engine.micProfile ? t(`device.profile.${engine.micProfile}`) : t("device.info.profile_none"),
      },
    ];
  });

  /** One line for the folded header: the model, how it connects and its USB id. */
  const summary = $derived.by((): string => {
    if (!mic) return t("device.info.no_mic");
    if (state.status === "loading") return t("device.info.loading");
    if (state.status !== "ready") return t("device.info.unavailable");
    const byKey = new Map(rows.map((row) => [row.key, row.value]));
    const model = engine.micProfile ? t(`device.profile.${engine.micProfile}`) : (byKey.get("model") ?? mic.name);
    return [model, byKey.get("connection"), byKey.get("usb_id")].filter(Boolean).join(" · ");
  });

  async function copy() {
    const text = rows.map((row) => `${row.label}: ${row.value ?? t("device.info.not_reported")}`).join("\n");
    try {
      await navigator.clipboard.writeText(text);
      toast.ok(t("device.info.copied"));
    } catch {
      toast.danger(t("device.info.copy_failed"));
    }
  }
</script>

<DeviceSection id="info" icon="info" title={t("device.info.title")} {summary}>
  {#if !mic}
    <p class="note">{t("device.info.no_mic")}</p>
  {:else if state.status === "loading"}
    <p class="note" aria-live="polite">{t("device.info.loading")}</p>
  {:else if state.status === "unavailable"}
    <p class="note">{t("device.info.unavailable")}</p>
  {:else}
    <div class="tools">
      <IconButton icon="copy" variant="ghost" size="sm" label={t("device.info.copy")} onclick={copy} />
    </div>
    <dl class="rows">
      {#each rows as row (row.key)}
        <div class="row">
          <dt>{row.label}</dt>
          <dd class={[row.mono && row.value && "mono", !row.value && "missing"]}>
            {row.value ?? t("device.info.not_reported")}
          </dd>
        </div>
      {/each}
    </dl>
  {/if}
</DeviceSection>

<style>
  .tools {
    display: flex;
    justify-content: flex-end;
    margin-bottom: var(--s-1);
  }

  .rows {
    display: grid;
    gap: var(--s-1);
    margin: 0;
  }

  .row {
    display: grid;
    grid-template-columns: minmax(120px, 2fr) minmax(0, 3fr);
    gap: var(--s-3);
    padding: var(--s-2) var(--s-3);
    border-radius: var(--r-md);
    background: var(--surface-2);
    font-size: var(--fs-sm);
  }

  dt {
    color: var(--ink-soft);
  }

  dd {
    margin: 0;
    overflow-wrap: anywhere;
    font-weight: 600;
  }

  .missing {
    color: var(--ink-soft);
    font-style: italic;
    font-weight: 400;
  }

  .note {
    margin: 0;
    color: var(--ink-soft);
    font-size: var(--fs-sm);
  }
</style>
