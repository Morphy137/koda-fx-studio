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
    confirmDialog,
    hueStyle,
    type Hue,
    type IconName,
    type MenuItem,
  } from "$lib/ui";
  import { findingKey, partitionFindings, type FindingGroup } from "./findings.js";
  import SessionGlyph from "./SessionGlyph.svelte";
  import {
    DEFAULT_ROUTE_VALUE,
    cardRouteState,
    defaultOutputName,
    endpointFromValue,
    routeOptions,
    routeValue,
    routingStatus,
    streamMixState,
  } from "./routing.js";
  import { groupSessions, sessionName } from "./session-icon.js";

  type Severity = StreamSafeFinding["severity"];
  type SessionCard = ReturnType<typeof groupSessions>[number];
  type RouteState = ReturnType<typeof cardRouteState>;

  const ROW_ICON_SIZE = 20;
  const SEVERITY_HUE: Record<Severity, Hue> = { problem: "danger", warning: "warn", info: "info" };
  const SEVERITY_ICON: Record<Severity, IconName> = { problem: "error", warning: "warning", info: "info" };
  const SCENARIOS = ["clear", "warnings", "problems", "all"];
  const MOCK_ROUTING_MODES = ["supported", "unsupported", "pending"] as const;
  const MOCK_CABLE_STATES = ["absent", "present"];
  const VOLUME_MIXER_URI = "ms-settings:apps-volume";

  const findingsId = $props.id();
  const sessionsId = `${findingsId}-sessions`;

  let modeInfoOpen = $state(false);
  let modeInfoAnchor = $state<HTMLButtonElement | undefined>();
  let sessionInfoOpen = $state(false);
  let sessionInfoAnchor = $state<HTMLButtonElement | undefined>();
  let streamMixInfoOpen = $state(false);
  let streamMixInfoAnchor = $state<HTMLButtonElement | undefined>();
  let settingsMessage = $state(false);
  let volumeMessage = $state(false);

  const snapshot = $derived(streamSafe.snapshot);
  const modeOn = $derived(snapshot?.stream_mode_active ?? false);
  const partition = $derived(partitionFindings(snapshot?.findings ?? []));
  const sessions = $derived(groupSessions(snapshot?.sessions ?? []));
  const marked = $derived(streamSafe.communications ?? []);
  const markingDisabled = $derived(streamSafe.busy || streamSafe.communications === null);
  const scenarioOptions = $derived(SCENARIOS.map((value) => ({ value, label: t(`stream_safe.scenario_${value}`) })));
  const mockRoutingOptions = $derived(
    MOCK_ROUTING_MODES.map((value) => ({ value, label: t(`stream_safe.mock_routing_${value}`) })),
  );
  const mockCableOptions = $derived(MOCK_CABLE_STATES.map((value) => ({ value, label: t(`stream_safe.mock_cable_${value}`) })));

  const routing = $derived(snapshot?.routing);
  const routingState = $derived(routingStatus(snapshot));
  const targets = $derived(routing?.targets ?? []);
  const devices = $derived(snapshot?.devices ?? []);
  const mix = $derived(streamMixState(routing));
  const defaultName = $derived(defaultOutputName(snapshot));
  const routeLabels = $derived({
    defaultLabel: defaultName ? t("stream_safe.routing.windows_default_named", { device: defaultName }) : t("stream_safe.routing.windows_default"),
    virtualName: (name: string) => t("stream_safe.routing.virtual_name", { name }),
    virtualDescription: t("stream_safe.routing.virtual_description"),
  });

  onMount(() => {
    void streamSafeUi.start();
    return () => void streamSafeUi.stop();
  });

  /** Opens a Windows settings page; false when it cannot be opened (browser preview, blocked). */
  async function openSettingsPage(uri: string): Promise<boolean> {
    if (backendMode !== "tauri") return false;
    try {
      await openUrl(uri);
      return true;
    } catch {
      return false;
    }
  }

  async function openSettings() {
    if (!(await openSettingsPage("ms-settings:sound"))) settingsMessage = true;
  }

  async function openVolumeMixer() {
    volumeMessage = !(await openSettingsPage(VOLUME_MIXER_URI));
  }

  async function resetAllRoutes() {
    const confirmed = await confirmDialog({
      title: t("stream_safe.routing.reset_all_title"),
      message: t("stream_safe.routing.reset_all_message"),
      confirmLabel: t("stream_safe.routing.reset_all_confirm"),
      cancelLabel: t("common.cancel"),
      danger: true,
    });
    if (confirmed) void streamSafeUi.resetAllRoutes();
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

  function sessionMenu(session: SessionCard, markable: boolean, isMarked: boolean, overridden: boolean): MenuItem[] {
    const items: MenuItem[] = [];
    if (markable) {
      items.push({
        id: "communications",
        kind: "checkbox",
        label: t("stream_safe.communications_mark"),
        checked: isMarked,
        disabled: markingDisabled,
        onselect: (checked) => void streamSafeUi.markCommunications(session.executable!, checked),
      });
    }
    if (overridden) {
      items.push({
        id: "reset-route",
        label: t("stream_safe.routing.reset"),
        icon: "refresh",
        disabled: streamSafe.busy,
        onselect: () => void streamSafeUi.resetRoute(session.pid),
      });
    }
    return items;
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

{#snippet routePicker(session: SessionCard, name: string, route: RouteState)}
  <div class="route">
    <div class="route-pick">
      <Select
        bind:value={
          () => routeValue(session.route),
          (value) => void streamSafeUi.setRoute(session.pid, endpointFromValue(value ?? DEFAULT_ROUTE_VALUE))
        }
        options={routeOptions(targets, session.route, routeLabels)}
        hue="blue"
        disabled={streamSafe.busy}
        aria-label={t("stream_safe.routing.output_label", { name })}
      />
      {#if route.overridden}
        <IconButton
          icon="refresh"
          size="sm"
          variant="soft"
          hue="neutral"
          label={t("stream_safe.routing.reset_for", { name })}
          disabled={streamSafe.busy}
          onclick={() => void streamSafeUi.resetRoute(session.pid)}
        />
      {/if}
    </div>
    {#if route.overridden}
      <div class="route-marks">
        <Badge hue="accent" variant="soft" size="sm">{t("stream_safe.routing.custom_badge")}</Badge>
        {#if route.virtual}
          <Badge hue="warn" variant="solid" size="sm" icon="warning">{t("stream_safe.routing.virtual_badge")}</Badge>
        {/if}
      </div>
    {/if}
  </div>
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
      <span class="mock-label">{t("stream_safe.mock_routing_label")}</span>
      <Select
        value={streamSafeUi.routingMode}
        options={mockRoutingOptions}
        aria-label={t("stream_safe.mock_routing_label")}
        onchange={(value) => streamSafeUi.setRoutingMode(value as (typeof MOCK_ROUTING_MODES)[number])}
      />
      <span class="mock-label">{t("stream_safe.mock_cable_label")}</span>
      <Select
        value={streamSafeUi.secondCable ? "present" : "absent"}
        options={mockCableOptions}
        aria-label={t("stream_safe.mock_cable_label")}
        onchange={(value) => streamSafeUi.setSecondCable(value === "present")}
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
        {#if routingState === "supported"}
          <span class="head-action">
            <Button size="sm" variant="soft" hue="neutral" icon="refresh" disabled={streamSafe.busy} onclick={() => void resetAllRoutes()}>
              {t("stream_safe.routing.reset_all")}
            </Button>
          </span>
        {/if}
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

      {#if routingState === "unsupported"}
        <Callout variant="info" title={t("stream_safe.routing.unsupported_title")}>
          <div class="unsupported">
            <p>{t("stream_safe.routing.unsupported_body")}</p>
            {#if routing?.reason}
              <p class="reason">{t("stream_safe.routing.unsupported_reason", { reason: routing.reason })}</p>
            {/if}
            <div>
              <Button size="sm" hue="neutral" onclick={() => void openVolumeMixer()}>{t("stream_safe.routing.open_volume_mixer")}</Button>
            </div>
          </div>
        </Callout>
        {#if volumeMessage}
          <Callout variant="info" role="status">{t("stream_safe.routing.open_manual")}</Callout>
        {/if}
      {/if}

      {#if sessions.length === 0}
        <EmptyState icon="volume" title={t("stream_safe.no_sessions_title")} description={t("stream_safe.no_sessions_body")} />
      {:else}
        <CardGrid items={sessions} label={t("stream_safe.sessions_title")}>
          {#snippet item(session)}
            {@const name = cardName(session)}
            {@const builtin = !session.system && isBuiltInCommunications(session.executable)}
            {@const markable = !session.system && canMarkCommunications(session.executable)}
            {@const isMarked = builtin || (markable && isCommunicationsApp(session.executable, marked))}
            {@const route = cardRouteState(session, routing, devices)}
            {@const menu = sessionMenu(session, markable, isMarked, route.kind === "picker" && route.overridden)}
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
                menuLabel={menu.length > 0 ? t("stream_safe.session_menu", { name }) : undefined}
              >
                {#snippet glyph()}<SessionGlyph bytes={session.icon_png} />{/snippet}
                {#snippet meta()}<span class="device">{devicesLabel(session)}</span>{/snippet}
              </CardTile>
            {/snippet}
            <div class="session">
              {#if menu.length > 0}
                <ContextMenu items={menu} label={t("stream_safe.session_menu", { name })}>
                  {@render tile()}
                </ContextMenu>
              {:else}
                {@render tile()}
              {/if}
              {#if route.kind === "picker"}
                {@render routePicker(session, name, route)}
              {:else if route.reason}
                <p class="route-reason">{t(`stream_safe.routing.reason_${route.reason}`)}</p>
              {/if}
            </div>
          {/snippet}
        </CardGrid>
      {/if}

      {#if routingState === "supported"}
        <div class="stream-mix">
          <Toggle label={t("stream_safe.stream_mix.title")} checked={false} disabled />
          <Badge hue="neutral" variant="soft" size="sm">{t("stream_safe.stream_mix.badge")}</Badge>
          <IconButton
            bind:ref={streamMixInfoAnchor}
            icon="info"
            size="sm"
            variant="ghost"
            hue="neutral"
            label={t("presets.info_label", { name: t("stream_safe.stream_mix.title") })}
            aria-expanded={streamMixInfoOpen}
            aria-haspopup="dialog"
            onclick={() => (streamMixInfoOpen = !streamMixInfoOpen)}
          />
          <p class={["stream-mix-note", !mix.cable && "muted"]}>
            {mix.cable ? t("stream_safe.stream_mix.cable_found", { name: mix.cable }) : t("stream_safe.stream_mix.cable_missing")}
          </p>
        </div>
        <InfoPopover
          bind:open={streamMixInfoOpen}
          anchor={streamMixInfoAnchor ?? null}
          placement="bottom-start"
          label={t("presets.info_label", { name: t("stream_safe.stream_mix.title") })}
          title={t("stream_safe.stream_mix.info_title")}
        >
          {t("stream_safe.stream_mix.info_body")}
        </InfoPopover>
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

  .head-action {
    margin-left: auto;
  }

  .mock {
    display: flex;
    flex-wrap: wrap;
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

  .session {
    display: grid;
    gap: var(--s-2);
    min-width: 0;
  }

  .route {
    display: grid;
    gap: var(--s-1);
    min-width: 0;
  }

  .route-pick {
    display: flex;
    align-items: center;
    gap: var(--s-2);
    min-width: 0;
  }

  .route-pick :global(.select) {
    flex: 1;
    min-width: 0;
  }

  .route-marks {
    display: flex;
    flex-wrap: wrap;
    gap: var(--s-1);
  }

  .route-reason {
    margin: 0;
    padding: 0 var(--s-1);
    color: var(--ink-soft);
    font-size: var(--fs-sm);
  }

  .unsupported {
    display: grid;
    gap: var(--s-2);
    justify-items: start;
  }

  .unsupported p {
    margin: 0;
  }

  .reason {
    font-size: var(--fs-sm);
    opacity: 0.8;
    overflow-wrap: anywhere;
  }

  .stream-mix {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-3);
    padding: var(--s-3) var(--s-4);
    border-radius: var(--r-lg);
    background: var(--surface);
    color: var(--ink);
    box-shadow: 0 var(--lift-1) 0 var(--shadow-color);
  }

  .stream-mix-note {
    flex: 1;
    min-width: 0;
    margin: 0;
    font-size: var(--fs-sm);
  }

  .stream-mix-note.muted {
    color: var(--ink-soft);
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
