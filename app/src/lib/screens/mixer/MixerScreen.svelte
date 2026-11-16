<script lang="ts">
  // Mixer: Stream Safe findings (what could leak into the stream and where to fix it) and the
  // audio sessions Windows reports, one card per app plus one for all "System sounds".
  import { onMount } from "svelte";
  import { goto } from "$app/navigation";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import { backendMode } from "$lib/audio/backend";
  import { canMarkCommunications, isBuiltInCommunications, isCommunicationsApp } from "$lib/audio/communications.js";
  import { streamSafe, streamSafeUi, type StreamSafeFinding } from "$lib/audio/stream-safe.svelte";
  import { t } from "$lib/i18n/index.svelte";
  import PageHeader from "$lib/shell/PageHeader.svelte";
  import {
    Badge,
    Button,
    Callout,
    CardGrid,
    CardTile,
    Collapsible,
    ContextMenu,
    EmptyState,
    Icon,
    IconButton,
    InfoPopover,
    Select,
    Toggle,
    hueStyle,
    type Hue,
    type IconName,
    type MenuItem,
  } from "$lib/ui";
  import { findingKey, partitionFindings, type FindingGroup } from "./findings.js";
  import SessionGlyph from "./SessionGlyph.svelte";
  import { groupSessions, sessionName } from "./session-icon.js";

  type Severity = StreamSafeFinding["severity"];
  type SessionCard = ReturnType<typeof groupSessions>[number];

  const ROW_ICON_SIZE = 20;
  const SEVERITY_HUE: Record<Severity, Hue> = { problem: "danger", warning: "warn", info: "info" };
  const SEVERITY_ICON: Record<Severity, IconName> = { problem: "error", warning: "warning", info: "info" };
  const SCENARIOS = ["clear", "warnings", "problems", "all"];

  const findingsId = $props.id();
  const sessionsId = `${findingsId}-sessions`;

  let modeInfoOpen = $state(false);
  let modeInfoAnchor = $state<HTMLButtonElement | undefined>();
  let sessionInfoOpen = $state(false);
  let sessionInfoAnchor = $state<HTMLButtonElement | undefined>();
  let settingsMessage = $state(false);

  const snapshot = $derived(streamSafe.snapshot);
  const modeOn = $derived(snapshot?.stream_mode_active ?? false);
  const partition = $derived(partitionFindings(snapshot?.findings ?? []));
  const sessions = $derived(groupSessions(snapshot?.sessions ?? []));
  const marked = $derived(streamSafe.communications ?? []);
  const markingDisabled = $derived(streamSafe.busy || streamSafe.communications === null);
  const scenarioOptions = $derived(SCENARIOS.map((value) => ({ value, label: t(`stream_safe.scenario_${value}`) })));

  onMount(() => {
    void streamSafeUi.start();
    return () => void streamSafeUi.stop();
  });

  async function openSettings() {
    if (backendMode !== "tauri") {
      settingsMessage = true;
      return;
    }
    try {
      await openUrl("ms-settings:sound");
    } catch {
      settingsMessage = true;
    }
  }

  function cardName(session: SessionCard): string {
    return session.system ? t("stream_safe.system_sounds") : sessionName(session, t("stream_safe.unknown_app"));
  }

  function devicesLabel(session: SessionCard): string {
    return session.devices.length > 0 ? session.devices.join(", ") : t("stream_safe.unknown_device");
  }

  function markLabel(name: string, isMarked: boolean): string {
    return t(isMarked ? "stream_safe.communications_remove" : "stream_safe.communications_add", { name });
  }

  function sessionMenu(session: SessionCard, name: string, isMarked: boolean): MenuItem[] {
    return [
      {
        id: "communications",
        kind: "checkbox",
        label: t("stream_safe.communications_mark"),
        checked: isMarked,
        disabled: markingDisabled,
        onselect: (checked) => void streamSafeUi.markCommunications(session.executable!, checked),
      },
    ];
  }

  function groupAction(group: FindingGroup): { label: string; run: () => void } | null {
    switch (group.destination) {
      case "voice":
        return { label: t("stream_safe.fix_disable_voice_monitor"), run: () => void streamSafeUi.fix("disable_voice_monitor") };
      case "soundboard":
        return {
          label: t("stream_safe.fix_disable_soundboard_monitor"),
          run: () => void streamSafeUi.fix("disable_soundboard_monitor"),
        };
      case "device":
        return { label: t("stream_safe.open_device"), run: () => void goto("/device") };
      case "windows":
        return { label: t("stream_safe.open_windows"), run: () => void openSettings() };
      default:
        return null;
    }
  }
</script>

{#snippet findingRow(finding: StreamSafeFinding)}
  <li class="row">
    <span class="row-icon" aria-hidden="true"><Icon name={SEVERITY_ICON[finding.severity]} size={ROW_ICON_SIZE} /></span>
    <span class="row-text">
      <strong class="row-title">{t(`${findingKey(finding)}.title`)}</strong>
      <span class="row-body">{t(`${findingKey(finding)}.body`, { detail: finding.detail ?? "" })}</span>
    </span>
  </li>
{/snippet}

<div class="mixer">
  <PageHeader title={t("nav.mixer")} icon="sliders">
    {#snippet actions()}
      <IconButton
        bind:ref={modeInfoAnchor}
        icon="info"
        size="sm"
        variant="ghost"
        hue="neutral"
        label={t("presets.info_label", { name: t("stream_safe.info_title") })}
        aria-expanded={modeInfoOpen}
        aria-haspopup="dialog"
        onclick={() => (modeInfoOpen = !modeInfoOpen)}
      />
      <Toggle
        label={t("stream_safe.mode_label")}
        checked={modeOn}
        disabled={streamSafe.status !== "observed" || streamSafe.busy}
        onchange={() => void streamSafeUi.toggle()}
      />
      <Badge hue={modeOn ? "ok" : "neutral"} variant={modeOn ? "solid" : "soft"} size="sm" dot>
        {t(modeOn ? "stream_safe.state_on" : "stream_safe.state_off")}
      </Badge>
    {/snippet}
  </PageHeader>
  <InfoPopover
    bind:open={modeInfoOpen}
    anchor={modeInfoAnchor ?? null}
    label={t("presets.info_label", { name: t("stream_safe.info_title") })}
    title={t("stream_safe.info_title")}
  >
    {t("stream_safe.info_body")}
  </InfoPopover>

  {#if streamSafeUi.mock}
    <div class="mock">
      <span class="mock-label">{t("stream_safe.mock_label")}</span>
      <Select
        value={streamSafeUi.scenario}
        options={scenarioOptions}
        aria-label={t("stream_safe.mock_label")}
        onchange={(value) => streamSafeUi.setScenario(value)}
      />
    </div>
  {/if}

  <section class="section" aria-labelledby={findingsId}>
    <header class="head">
      <h2 id={findingsId} class="display">{t("stream_safe.findings_title")}</h2>
    </header>
    {#if !snapshot}
      <Callout variant="warn" title={t("stream_safe.unknown_title")}>{t("stream_safe.unknown_body")}</Callout>
    {:else}
      {#if partition.groups.length === 0}
        <Callout variant="ok" title={t("stream_safe.all_clear_title")}>{t("stream_safe.all_clear_body")}</Callout>
      {:else}
        <div class="groups">
          {#each partition.groups as group (group.destination)}
            {@const action = groupAction(group)}
            <div class="group" style={hueStyle(SEVERITY_HUE[group.severity])}>
              <ul class="rows">
                {#each group.findings as finding (finding.code)}
                  {@render findingRow(finding)}
                {/each}
              </ul>
              {#if action}
                <div class="group-action">
                  <Button size="sm" hue="neutral" disabled={streamSafe.busy} onclick={action.run}>{action.label}</Button>
                </div>
              {/if}
            </div>
          {/each}
        </div>
      {/if}
      {#if settingsMessage}
        <Callout variant="info" role="status">{t("stream_safe.windows_manual")}</Callout>
      {/if}
      {#if partition.notes.length > 0}
        <Collapsible variant="card">
          {#snippet trigger()}
            <span class="notes-trigger">
              <Icon name="info" size={ROW_ICON_SIZE} />
              <span class="display">{t("stream_safe.notes_title")}</span>
              <Badge hue="info" variant="soft" size="sm">{partition.notes.length}</Badge>
            </span>
          {/snippet}
          <ul class="rows notes">
            {#each partition.notes as finding (finding.code)}
              {@render findingRow(finding)}
            {/each}
          </ul>
        </Collapsible>
      {/if}
    {/if}
  </section>

  {#if snapshot}
    <section class="section" aria-labelledby={sessionsId}>
      <header class="head">
        <h2 id={sessionsId} class="display">{t("stream_safe.sessions_title")}</h2>
        <IconButton
          bind:ref={sessionInfoAnchor}
          icon="info"
          size="sm"
          variant="ghost"
          hue="neutral"
          label={t("presets.info_label", { name: t("stream_safe.sessions_title") })}
          aria-expanded={sessionInfoOpen}
          aria-haspopup="dialog"
          onclick={() => (sessionInfoOpen = !sessionInfoOpen)}
        />
      </header>
      <InfoPopover
        bind:open={sessionInfoOpen}
        anchor={sessionInfoAnchor ?? null}
        placement="bottom-start"
        label={t("presets.info_label", { name: t("stream_safe.sessions_title") })}
        title={t("stream_safe.sessions_title")}
      >
        {t("stream_safe.sessions_info")}
      </InfoPopover>

      {#if sessions.length === 0}
        <EmptyState icon="volume" title={t("stream_safe.no_sessions_title")} description={t("stream_safe.no_sessions_body")} />
      {:else}
        <CardGrid items={sessions} label={t("stream_safe.sessions_title")}>
          {#snippet item(session)}
            {@const name = cardName(session)}
            {@const builtin = !session.system && isBuiltInCommunications(session.executable)}
            {@const markable = !session.system && canMarkCommunications(session.executable)}
            {@const isMarked = builtin || (markable && isCommunicationsApp(session.executable, marked))}
            {#snippet tile()}
              <CardTile
                {name}
                hue="blue"
                hint={t("stream_safe.devices_hint", { devices: devicesLabel(session) })}
                progress={Math.max(0, Math.min(1, session.level))}
                progressLabel={t("stream_safe.level")}
                favorite={isMarked}
                favoriteLabel={builtin ? t("stream_safe.communications_builtin") : markLabel(name, isMarked)}
                onToggleFavorite={builtin || markable
                  ? () => {
                      if (markable && !markingDisabled) void streamSafeUi.markCommunications(session.executable!, !isMarked);
                    }
                  : undefined}
                menuLabel={markable ? t("stream_safe.session_menu", { name }) : undefined}
              >
                {#snippet glyph()}<SessionGlyph bytes={session.icon_png} />{/snippet}
                {#snippet meta()}<span class="device">{devicesLabel(session)}</span>{/snippet}
              </CardTile>
            {/snippet}
            {#if markable}
              <ContextMenu items={sessionMenu(session, name, isMarked)} label={t("stream_safe.session_menu", { name })}>
                {@render tile()}
              </ContextMenu>
            {:else}
              {@render tile()}
            {/if}
          {/snippet}
        </CardGrid>
      {/if}
    </section>
  {/if}
</div>

<style>
  .mixer {
    display: grid;
    gap: var(--s-5);
  }

  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-2);
    margin-bottom: var(--s-3);
  }

  .section {
    display: grid;
    gap: var(--s-3);
    min-width: 0;
  }

  .section > .head {
    margin-bottom: 0;
  }

  .mock {
    display: flex;
    align-items: center;
    gap: var(--s-2);
  }

  .mock-label {
    font-size: var(--fs-sm);
  }

  .groups {
    display: grid;
    gap: var(--s-3);
  }

  .group {
    display: flex;
    align-items: center;
    gap: var(--s-4);
    padding: var(--s-4) var(--s-5);
    border-radius: var(--r-lg);
    background: var(--c);
    color: var(--on-c);
  }

  .rows {
    display: grid;
    flex: 1;
    gap: var(--s-3);
    min-width: 0;
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .row {
    display: flex;
    gap: var(--s-3);
    min-width: 0;
  }

  .row-icon {
    display: grid;
    flex: none;
    margin-top: 1px;
  }

  .row-text {
    display: grid;
    gap: var(--s-1);
    min-width: 0;
  }

  .row-title {
    font-size: var(--fs-md);
    line-height: 1.3;
  }

  .row-body {
    font-size: var(--fs-sm);
    line-height: 1.4;
    overflow-wrap: anywhere;
  }

  .group-action {
    flex: none;
  }

  .notes {
    padding-top: var(--s-2);
  }

  .notes-trigger {
    display: inline-flex;
    align-items: center;
    gap: var(--s-2);
  }

  .device {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  @media (max-width: 760px) {
    .group {
      flex-direction: column;
      align-items: stretch;
    }

    .group-action {
      align-self: flex-end;
    }
  }
</style>
