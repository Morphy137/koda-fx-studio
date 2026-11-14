<script lang="ts">
  // Diagnostics, folded away until asked for: the latency breakdown, stream health counters, the
  // reconnection count and reason, and the recent engine events as a small animated log.
  import { flip } from "svelte/animate";
  import { engine, eventLabel, formatMilliseconds, reconnectReasonLabel } from "$lib/audio";
  import { getLocale, t } from "$lib/i18n/index.svelte";
  import { Collapsible, Icon, flyIn, tokenEasing, tokenMs } from "$lib/ui";
  import StatTile from "./StatTile.svelte";

  const ICON_SIZE = 22;
  const ENTER_OFFSET_PX = 12;

  let open = $state(false);

  const status = $derived(engine.engine);
  const unavailable = $derived(t("audio.diagnostics.unavailable"));

  function milliseconds(value: number | null | undefined): string {
    const text = formatMilliseconds(value);
    return text === null ? unavailable : t("audio.diagnostics.ms", { value: text });
  }

  function clock(at: number): string {
    return new Date(at).toLocaleTimeString(getLocale(), { hour12: false });
  }

  const underruns = $derived((status?.cable_path.underruns ?? 0) + (status?.monitor_path.underruns ?? 0));
  const overruns = $derived((status?.cable_path.overrun_frames ?? 0) + (status?.monitor_path.overrun_frames ?? 0));
  const discontinuities = $derived(status?.capture_discontinuities ?? 0);
</script>

<Collapsible bind:open variant="card" class="diagnostics">
  {#snippet trigger()}
    <span class="trigger">
      <Icon name="clock" size={ICON_SIZE} />
      <span class="display">{t("device.diag.title")}</span>
    </span>
  {/snippet}

  <div class="body">
    <div class="tiles">
      <StatTile label={t("device.diag.chain_latency")} value={milliseconds(engine.meters?.latency_ms)} hue="blue" />
      <StatTile label={t("audio.diagnostics.latency_cable")} value={milliseconds(status?.latency.cable_ms)} hue="green" />
      <StatTile label={t("audio.diagnostics.latency_monitor")} value={milliseconds(status?.latency.monitor_ms)} hue="purple" />
      <StatTile label={t("device.diag.underruns")} value={String(underruns)} alert={underruns > 0} />
      <StatTile label={t("device.diag.overruns")} value={String(overruns)} alert={overruns > 0} />
      <StatTile label={t("audio.diagnostics.discontinuities")} value={String(discontinuities)} alert={discontinuities > 0} />
      <StatTile label={t("device.diag.reconnections")} value={String(engine.reconnections)} hue="yellow" />
    </div>

    {#if status?.reconnect_reason}
      <p class="reason"><Icon name="refresh" size={18} />{reconnectReasonLabel(status.reconnect_reason)}</p>
    {/if}

    <h4 class="display-sm log-title">{t("audio.diagnostics.events")}</h4>
    {#if engine.events.length === 0}
      <p class="empty">{t("device.diag.no_events")}</p>
    {:else}
      <ul class="log" role="list" aria-live="polite">
        {#each engine.events as entry (entry.id)}
          <li
            class="entry"
            animate:flip={{ duration: tokenMs("--dur-3"), easing: tokenEasing("--ease-out") }}
            in:flyIn={{ y: -ENTER_OFFSET_PX }}
          >
            <span class="time mono">{clock(entry.at)}</span>
            <span class="text">{eventLabel(entry.event)}</span>
          </li>
        {/each}
      </ul>
    {/if}
  </div>
</Collapsible>

<style>
  .trigger {
    display: inline-flex;
    align-items: center;
    gap: var(--s-3);
  }

  .body {
    display: grid;
    gap: var(--s-4);
    padding-top: var(--s-2);
  }

  .tiles {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(150px, 1fr));
    gap: var(--s-3);
  }

  .reason {
    display: flex;
    align-items: center;
    gap: var(--s-2);
    color: var(--ink-soft);
  }

  .log-title {
    color: var(--ink-soft);
  }

  .log {
    display: grid;
    gap: var(--s-2);
    max-height: 200px;
    margin: 0;
    padding: 0;
    overflow: auto;
    list-style: none;
  }

  .entry {
    display: flex;
    gap: var(--s-3);
    padding: var(--s-2) var(--s-3);
    border-radius: var(--r-md);
    background: var(--surface-2);
    font-size: var(--fs-sm);
  }

  .time {
    flex: none;
    color: var(--ink-soft);
  }

  .empty {
    color: var(--ink-soft);
    font-size: var(--fs-sm);
  }
</style>
