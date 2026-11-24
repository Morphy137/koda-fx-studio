<script lang="ts">
  // Stream Safe screen (route /mixer): the setup check (what could leak into a call or screen share
  // and where to fix it) and the apps playing audio, one card per app plus one for all "System
  // sounds". Each card shows where the app plays; its menu can send the app to another output.
  import { onMount } from "svelte";
  import { goto } from "$app/navigation";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import { backendMode, invoke } from "$lib/audio/backend";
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
    cardRouteState,
    defaultOutputName,
    hasRouteOverride,
    routeChoices,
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
  let findingsInfoOpen = $state(false);
  let findingsInfoAnchor = $state<HTMLButtonElement | undefined>();
  let notesOpen = $state(false);
  let notesAnchor = $state<HTMLButtonElement | undefined>();
  let sessionInfoOpen = $state(false);
  let sessionInfoAnchor = $state<HTMLButtonElement | undefined>();
  let settingsMessage = $state(false);
  let recordingMessage = $state(false);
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
  const showResetAll = $derived(routingState === "supported" && hasRouteOverride(sessions));
  const routeLabels = $derived({
    defaultLabel: defaultName ? t("stream_safe.routing.windows_default_named", { device: defaultName }) : t("stream_safe.routing.windows_default"),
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

  /** The classic Sound panel on its Recording tab, where "Listen to this device" is switched off. */
  async function openRecordingDevices() {
    recordingMessage = false;
    if (backendMode !== "tauri") {
      recordingMessage = true;
      return;
    }
    try {
      await invoke("stream_safe_open_recording_devices");
    } catch {
      recordingMessage = true;
    }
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

  /** The routable app's outputs, flat in the card menu: one radio per output under a "Play on"
   * heading, the current one checked. Virtual cables come last under their own heading, so the
   * warning never depends on the label fitting the menu width. */
  function playOnItems(session: SessionCard): MenuItem[] {
    const choices = routeChoices(targets, session.route, routeLabels);
    const radio = (choice: (typeof choices)[number]): MenuItem => ({
      id: choice.id,
      kind: "radio",
      label: choice.label,
      icon: choice.virtual ? "warning" : undefined,
      checked: choice.checked,
      disabled: streamSafe.busy,
      onselect: () => {
        if (!choice.checked) void streamSafeUi.setRoute(session.pid, choice.endpointId);
      },
    });
    const virtual = choices.filter((choice) => choice.virtual);
    const items: MenuItem[] = [
      { kind: "heading", id: "play-on-heading", label: t("stream_safe.routing.play_on") },
      ...choices.filter((choice) => !choice.virtual).map(radio),
    ];
    if (virtual.length > 0) {
      items.push({ kind: "heading", id: "virtual-heading", label: t("stream_safe.routing.virtual_heading") });
      items.push(...virtual.map(radio));
    }
    return items;
  }

  function sessionMenu(session: SessionCard, route: RouteState, markable: boolean, isMarked: boolean): MenuItem[] {
    const items: MenuItem[] = [];
    if (markable) {
      // The same star as the card, so the menu and the card read the same way.
      items.push({
        id: "communications",
        label: t(isMarked ? "stream_safe.communications_unmark_short" : "stream_safe.communications_mark_short"),
        icon: isMarked ? "star-filled" : "star",
        disabled: markingDisabled,
        onselect: () => void streamSafeUi.markCommunications(session.executable!, !isMarked),
      });
    }
    if (route.kind === "picker") {
      if (items.length > 0) items.push({ kind: "separator", id: "routing-separator" });
      items.push(...playOnItems(session));
      if (route.overridden) {
        items.push({ kind: "separator", id: "reset-separator" });
        items.push({
          id: "reset-route",
          label: t("stream_safe.routing.reset"),
          icon: "refresh",
          disabled: streamSafe.busy,
          onselect: () => void streamSafeUi.resetRoute(session.pid),
        });
      }
    }
    return items;
  }

  /** Tooltip of a card: the outputs, plus why an override or a missing menu matters. */
  function cardHint(session: SessionCard, route: RouteState): string {
    if (route.kind === "own_app") return t("stream_safe.own_app_hint", { device: devicesLabel(session) });
    const parts = [t("stream_safe.devices_hint", { devices: devicesLabel(session) })];
    if (route.overridden && route.virtual) parts.push(t("stream_safe.routing.virtual_description"));
    if (route.reason) parts.push(t(`stream_safe.routing.reason_${route.reason}`));
    return parts.join(". ");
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
      case "recording":
        return { label: t("stream_safe.open_recording"), run: () => void openRecordingDevices() };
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
  <div class="intro" data-tour="stream-safe">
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
  </div>
  <InfoPopover
    bind:open={modeInfoOpen}
    anchor={modeInfoAnchor ?? null}
    label={t("presets.info_label", { name: t("stream_safe.info_title") })}
    title={t("stream_safe.info_title")}
  >
    <div class="pop-body">
      <p>{t("stream_safe.page_lead")}</p>
      <p>{t("stream_safe.info_body")}</p>
    </div>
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
      <IconButton
        bind:ref={findingsInfoAnchor}
        icon="info"
        size="sm"
        variant="ghost"
        hue="neutral"
        label={t("presets.info_label", { name: t("stream_safe.findings_title") })}
        aria-expanded={findingsInfoOpen}
        aria-haspopup="dialog"
        onclick={() => (findingsInfoOpen = !findingsInfoOpen)}
      />
      {#if snapshot}
        <span class="head-action status">
          {#if partition.groups.length === 0}
            <Badge hue="ok" variant="solid" size="sm" icon="check">{t("stream_safe.all_clear_title")}</Badge>
          {/if}
          {#if partition.notes.length > 0}
            <Button
              bind:ref={notesAnchor}
              size="sm"
              variant="soft"
              hue="info"
              icon="info"
              aria-expanded={notesOpen}
              aria-haspopup="dialog"
              onclick={() => (notesOpen = !notesOpen)}
            >
              {t("stream_safe.notes_title")}
              <Badge hue="info" variant="solid" size="sm">{partition.notes.length}</Badge>
            </Button>
          {/if}
        </span>
      {/if}
    </header>
    <InfoPopover
      bind:open={findingsInfoOpen}
      anchor={findingsInfoAnchor ?? null}
      placement="bottom-start"
      label={t("presets.info_label", { name: t("stream_safe.findings_title") })}
      title={t("stream_safe.findings_title")}
    >
      {t("stream_safe.findings_lead")}
    </InfoPopover>
    {#if !snapshot}
      <Callout variant="warn" title={t("stream_safe.unknown_title")}>{t("stream_safe.unknown_body")}</Callout>
    {:else}
      {#if partition.groups.length > 0}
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
      {#if recordingMessage}
        <Callout variant="info" role="status">{t("stream_safe.recording_manual")}</Callout>
      {/if}
      <InfoPopover
        bind:open={notesOpen}
        anchor={notesAnchor ?? null}
        placement="bottom-end"
        label={t("stream_safe.notes_title")}
        title={t("stream_safe.notes_title")}
      >
        <ul class="rows notes">
          {#each partition.notes as finding (finding.code)}
            {@render findingRow(finding)}
          {/each}
        </ul>
      </InfoPopover>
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
          {#if showResetAll}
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
        <div class="pop-body">
          <p>{t("stream_safe.sessions_lead")}</p>
          <p>{t("stream_safe.sessions_info")}</p>
          <p class="muted">
            {t("stream_safe.stream_mix.body")}
            {#if routing}
              {mix.cable ? t("stream_safe.stream_mix.cable_found", { name: mix.cable }) : t("stream_safe.stream_mix.cable_missing")}
            {/if}
          </p>
        </div>
      </InfoPopover>

      {#if sessions.length === 0}
        <EmptyState icon="volume" title={t("stream_safe.no_sessions_title")} description={t("stream_safe.no_sessions_body")} />
      {:else}
        <CardGrid items={sessions} label={t("stream_safe.sessions_title")}>
          {#snippet item(session)}
            {@const name = cardName(session)}
            {@const route = cardRouteState(session, routing, devices)}
            {@const ownApp = route.kind === "own_app"}
            {@const builtin = !session.system && !ownApp && isBuiltInCommunications(session.executable)}
            {@const markable = !session.system && !ownApp && canMarkCommunications(session.executable)}
            {@const isMarked = builtin || (markable && isCommunicationsApp(session.executable, marked))}
            {@const menu = sessionMenu(session, route, markable, isMarked)}
            {#snippet tile()}
              <CardTile
                {name}
                hue="blue"
                hint={cardHint(session, route)}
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
                {#snippet meta()}
                  {#if ownApp}
                    <span class="device">{t("stream_safe.own_app_meta", { device: devicesLabel(session) })}</span>
                  {:else if route.overridden && route.virtual}
                    <!-- The badge alone: next to it the device name would shrink to nothing; the
                         card tooltip still names the device. -->
                    <span class="mark mark-virtual">
                      <Badge hue="warn" variant="solid" size="sm" icon="warning">{t("stream_safe.routing.virtual_badge")}</Badge>
                    </span>
                  {:else}
                    <span class="device">{devicesLabel(session)}</span>
                    {#if route.overridden}
                      <span class="mark">· {t("stream_safe.routing.custom_output")}</span>
                    {/if}
                  {/if}
                {/snippet}
              </CardTile>
            {/snippet}
            {#if menu.length > 0}
              <ContextMenu items={menu} label={t("stream_safe.session_menu", { name })}>
                {@render tile()}
              </ContextMenu>
            {:else}
              {@render tile()}
            {/if}
          {/snippet}
        </CardGrid>
      {/if}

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
    </section>

  {/if}
</div>

<style>
  .mixer {
    display: grid;
    gap: var(--s-5);
  }

  .intro {
    display: grid;
    min-width: 0;
  }

  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-2);
  }

  .section {
    display: grid;
    gap: var(--s-3);
    min-width: 0;
  }

  .head-action {
    margin-left: auto;
  }

  /* All clear and the notes button share one compact line at the end of the section header. */
  .status {
    display: inline-flex;
    align-items: center;
    gap: var(--s-2);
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

  .pop-body {
    display: grid;
    gap: var(--s-2);
  }

  .pop-body p {
    margin: 0;
  }

  /* Popovers have their own surface colour, so a secondary paragraph is dimmed, not re-inked. */
  .pop-body .muted {
    opacity: 0.8;
  }

  .device {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .mark {
    flex: none;
  }

  /* The warning badge sits in the 16px meta line of a card, so it is trimmed to that height. */
  .mark-virtual :global(.badge) {
    height: var(--s-4);
    padding: 0 var(--s-1);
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
