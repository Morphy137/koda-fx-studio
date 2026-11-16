<script lang="ts">
  import { onMount } from 'svelte';
  import { streamSafe, streamSafeUi } from '$lib/audio/stream-safe.svelte';
  import { t } from '$lib/i18n/index.svelte';
  import PageHeader from '$lib/shell/PageHeader.svelte';
  import { Badge, Button, Callout, CardGrid, CardTile, ContextMenu, IconButton, InfoPopover, Toggle } from '$lib/ui';
  import { checksClear, indicatorStatus } from '$lib/audio/stream-safe.js';
  import { openUrl } from '@tauri-apps/plugin-opener';
  import { backendMode } from '$lib/audio/backend';
  import SessionGlyph from './SessionGlyph.svelte';
  import Icon from '$lib/ui/icons/Icon.svelte';
  import { sessionName, groupSessions } from './session-icon.js';
  import { canMarkCommunications, isCommunicationsApp } from '$lib/audio/communications.js';
  import { groupFindings } from './findings.js';
  let infoOpen = $state(false);
  let anchor = $state<HTMLButtonElement | undefined>();
  let sessionAnchor = $state<HTMLButtonElement | undefined>();
  let sessionInfoOpen = $state(false);
  let settingsMessage = $state(false);
  async function openSettings() {
    if (backendMode !== 'tauri') { settingsMessage = true; return; }
    try { await openUrl('ms-settings:sound'); } catch { settingsMessage = true; }
  }
  const snapshot = $derived(streamSafe.snapshot);
  const sessions = $derived(groupSessions(snapshot?.sessions ?? []));
  const status = $derived(indicatorStatus(snapshot));
  const clearChecks = $derived(checksClear(snapshot));
  const groups = $derived(groupFindings((snapshot?.findings ?? []).filter(f => !clearChecks || f.code !== 'stream_safe.listen_unknown')));
  onMount(() => { void streamSafeUi.start(); return () => { void streamSafeUi.stop(); }; });
</script>

<div class="mixer">
  <PageHeader title={t('nav.mixer')} icon="sliders">
    {#snippet actions()}
      <Badge hue={status === 'warning' ? 'warn' : status === 'clear' ? 'ok' : 'neutral'} style="--on-warn: var(--sunken)" size="sm" dot>{t(`stream_safe.status_${status}`)}</Badge>
      <span class="mode-label">{t('stream_safe.mode_label')}</span>
      <Badge hue={snapshot?.stream_mode_active ? 'ok' : 'neutral'} size="sm">{snapshot?.stream_mode_active ? t('stream_safe.state_on') : t('stream_safe.state_off')}</Badge>
      <IconButton bind:ref={anchor} icon="info" size="sm" variant="ghost" hue="neutral" label={t('stream_safe.info_title')} aria-expanded={infoOpen} aria-haspopup="dialog" onclick={() => infoOpen = !infoOpen} />
      {#key streamSafe.busy}
        <Toggle checked={snapshot?.stream_mode_active ?? false} disabled={streamSafe.status !== 'observed' || streamSafe.busy} aria-label={t('stream_safe.info_title')} onchange={() => void streamSafeUi.toggle()} />
      {/key}
    {/snippet}
  </PageHeader>
  <InfoPopover bind:open={infoOpen} anchor={anchor ?? null} label={t('stream_safe.info_title')} title={t('stream_safe.info_title')}>{t('stream_safe.info_body')}</InfoPopover>
  {#if streamSafeUi.mock}
    <label>{t('stream_safe.mock_label')}
      <select value={streamSafeUi.scenario} onchange={(e) => streamSafeUi.setScenario(e.currentTarget.value)}>
        <option value="unknown">{t('stream_safe.scenario_unknown')}</option>
        <option value="shared">{t('stream_safe.scenario_shared')}</option>
        <option value="routing">{t('stream_safe.scenario_routing')}</option>
        <option value="clear">{t('stream_safe.scenario_clear')}</option>
        <option value="all">{t('stream_safe.scenario_all')}</option>
      </select>
    </label>
  {/if}
  {#if !snapshot}
    <Callout variant="warn" style="--on-warn: var(--sunken)" title={t('stream_safe.unknown_title')}>{t('stream_safe.unknown_body')}</Callout>
  {:else}
    {#if clearChecks}
      <Callout variant="ok" title={t('stream_safe.checks_clear')}>
        {t(snapshot.listen == null ? 'stream_safe.listen_disclaimer' : 'stream_safe.no_findings')}
        {#if snapshot.listen == null}<Button size="sm" variant="soft" onclick={() => void openSettings()}>{t('stream_safe.open_windows')}</Button>{/if}
      </Callout>
    {:else}
      <h2 class="section-title">{t('stream_safe.findings_title')}</h2>
      {#each groups as group}
        <Callout variant={group.severity === 'warning' ? 'warn' : 'info'} style="--on-warn: var(--sunken)" class="finding">
          <div class="finding-row">
            <div class="finding-copy">
              {#each group.findings as finding}
                <div class="finding-item"><Icon name={finding.severity === 'warning' ? 'warning' : 'info'} /><div><strong>{t(finding.code)}</strong><div>{t(`stream_safe.action.${finding.action}`)}</div></div></div>
              {/each}
            </div>
            {#if group.action === 'disable_voice_monitor' || group.action === 'disable_soundboard_monitor'}
              <Button size="sm" variant="soft" disabled={streamSafe.busy} onclick={() => void streamSafeUi.fix(group.action)}>{t(`stream_safe.fix_${group.action}`)}</Button>
            {:else if group.action === 'inspect_cable' || group.action === 'retry_exclusive'}
              <a class="device-link" href="/device">{t('stream_safe.open_device')}</a>
            {:else}
              <Button size="sm" variant="soft" onclick={() => void openSettings()}>{t('stream_safe.open_windows')}</Button>
            {/if}
          </div>
        </Callout>
      {/each}
      {#if snapshot.findings.length === 0}<Callout variant="info">{t('stream_safe.incomplete')}</Callout>{/if}

    {/if}
    {#if settingsMessage}<p role="status">{t('stream_safe.windows_manual')}</p>{/if}
    <div class="section-heading">
      <h2 class="section-title">{t('stream_safe.sessions_title')}</h2>
      <IconButton bind:ref={sessionAnchor} icon="info" size="sm" variant="ghost" hue="neutral" label={t('stream_safe.sessions_title')} aria-expanded={sessionInfoOpen} aria-haspopup="dialog" onclick={() => sessionInfoOpen = !sessionInfoOpen} />
      <InfoPopover bind:open={sessionInfoOpen} anchor={sessionAnchor ?? null} label={t('stream_safe.sessions_title')} title={t('stream_safe.sessions_title')}>{t('stream_safe.communications_help')} {#if !snapshot.sessions_complete}{t('stream_safe.sessions_incomplete')}{/if}</InfoPopover>
    </div>
    {#if snapshot.session_error}<Callout variant="warn" style="--on-warn: var(--sunken)" title={t('stream_safe.session_error')}>{t('stream_safe.unknown_body')}</Callout>{/if}

    {#if sessions.length === 0}<p>{t('stream_safe.no_sessions')}</p>{/if}
    <CardGrid items={sessions} label={t('stream_safe.sessions_title')}>
      {#snippet item(session)}
        {@const marked = session.pid !== 0 && isCommunicationsApp(session.executable, streamSafe.communications ?? [])}
        {@const available = session.pid !== 0 && canMarkCommunications(session.executable)}
        {@const name = session.pid === 0 ? t('stream_safe.system_sounds') : sessionName(session, t('stream_safe.unknown_app'))}
        {#snippet tile()}
          <CardTile {name} hue="blue" hint={session.endpoint_name || t('stream_safe.unknown_device')} menuLabel={available ? t('stream_safe.session_menu') : undefined} progress={Math.max(0, Math.min(1, session.level))} progressLabel={t('stream_safe.level')}>
            {#snippet glyph()}<SessionGlyph bytes={session.icon_png} />{/snippet}
            {#snippet meta()}<span class="session-device">{session.endpoint_name || t('stream_safe.unknown_device')}</span>{/snippet}
          </CardTile>
        {/snippet}
        {#if available}
          <div class="session-wrap">
            <ContextMenu label={t('stream_safe.session_menu')} items={[{ id: 'communications', kind: 'checkbox', label: t('stream_safe.communications_mark'), checked: marked, disabled: streamSafe.busy || streamSafe.communications === null, onselect: (checked) => void streamSafeUi.markCommunications(session.executable!, checked) }]}>
              {@render tile()}
            </ContextMenu>
            <div class="session-control">{#key streamSafe.busy}<Toggle size="sm" checked={marked} disabled={streamSafe.busy || streamSafe.communications === null} aria-label={`${t('stream_safe.communications_mark')}: ${name}`} onchange={(checked) => void streamSafeUi.markCommunications(session.executable!, checked)} />{/key}</div>
          </div>
        {:else}
          {@render tile()}
        {/if}
      {/snippet}
    </CardGrid>
  {/if}
</div>
<style>
  .mixer { display: grid; gap: var(--s-4); }
  .mode-label { white-space: nowrap; }
  select { margin-left: var(--s-2); color: var(--ink); background: var(--surface); }
  p { line-height: 1.4; }
  .section-heading { display: flex; align-items: center; gap: var(--s-2); }
  .section-title { font-family: var(--font-display); font-size: var(--fs-lg); text-transform: uppercase; }
  :global(.finding .content) { flex: 1; }
  :global(.finding > .icon) { display: none; }
  :global(.finding .btn) { background: var(--surface); color: var(--ink); --shade: var(--shadow-color); }
  .finding-row { display: flex; align-items: center; justify-content: space-between; gap: var(--s-4); }
  .finding-copy { display: grid; gap: var(--s-2); min-width: 0; }
  .finding-item { display: flex; gap: var(--s-2); }
  .device-link { color: inherit; font-weight: 700; white-space: nowrap; }
  .session-wrap { position: relative; }
  .session-control { position: absolute; right: var(--s-2); bottom: var(--s-2); }
  :global(.session-wrap .more) { right: calc(var(--ctl-md) + var(--s-2)); }

  .session-device { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  @media (max-width: 700px) { .finding-row { align-items: flex-start; flex-direction: column; } }
</style>
