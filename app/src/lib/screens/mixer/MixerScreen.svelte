<script lang="ts">
  import { onMount } from 'svelte';
  import { streamSafe, streamSafeUi, type StreamSafeSession } from '$lib/audio/stream-safe.svelte';
  import { t } from '$lib/i18n/index.svelte';
  import PageHeader from '$lib/shell/PageHeader.svelte';
  import { Button, Callout, CardGrid, CardTile, InfoPopover } from '$lib/ui';
  import { openUrl } from '@tauri-apps/plugin-opener';
  import { backendMode } from '$lib/audio/backend';
  import SessionGlyph from './SessionGlyph.svelte';
  import { sessionName } from './session-icon.js';
  import { executableName, canMarkCommunications, isBuiltInCommunications, isCommunicationsApp } from '$lib/audio/communications.js';
  let infoOpen = $state(false);
  let anchor = $state<HTMLButtonElement | null>(null);
  let settingsMessage = $state(false);
  async function openSettings() {
    if (backendMode !== 'tauri') { settingsMessage = true; return; }
    try { await openUrl('ms-settings:sound'); } catch { settingsMessage = true; }
  }
  async function markSession(event: Event, executable: string) {
    const input = event.currentTarget as HTMLInputElement;
    await streamSafeUi.markCommunications(executable, input.checked);
    input.checked = isCommunicationsApp(executable, streamSafe.communications ?? []);
  }
  const snapshot = $derived(streamSafe.snapshot);
  const sessions = $derived((snapshot?.sessions ?? []).map((session: StreamSafeSession) => ({ ...session, id: `${session.endpoint_id}:${session.instance_id}` })));
  onMount(() => { void streamSafeUi.start(); return () => { void streamSafeUi.stop(); }; });
</script>

<div class="mixer">
  <PageHeader title={t('nav.mixer')} icon="sliders">
    {#snippet actions()}
      <button bind:this={anchor} class="info" aria-label={t('stream_safe.info_title')} aria-expanded={infoOpen} onclick={() => infoOpen = !infoOpen}>ⓘ</button>
      <Button variant="soft" disabled={streamSafe.status !== 'observed' || streamSafe.busy} onclick={() => void streamSafeUi.toggle()}>{snapshot?.stream_mode_active ? t('stream_safe.mode_on') : t('stream_safe.mode_off')}</Button>
    {/snippet}
  </PageHeader>
  <InfoPopover bind:open={infoOpen} {anchor} label={t('stream_safe.info_title')} title={t('stream_safe.info_title')}>{t('stream_safe.info_body')}</InfoPopover>
  {#if streamSafeUi.mock}
    <label>{t('stream_safe.mock_label')}
      <select onchange={(e) => streamSafeUi.setScenario(e.currentTarget.value)}>
        <option value="unknown">{t('stream_safe.scenario_unknown')}</option>
        <option value="shared">{t('stream_safe.scenario_shared')}</option>
        <option value="routing">{t('stream_safe.scenario_routing')}</option>
        <option value="clear">{t('stream_safe.scenario_clear')}</option>
        <option value="all">{t('stream_safe.scenario_all')}</option>
      </select>
    </label>
  {/if}
  {#if !snapshot}
    <Callout variant="warn" title={t('stream_safe.unknown_title')}>{t('stream_safe.unknown_body')}</Callout>
  {:else}
    <Callout variant={snapshot.findings.some(f => f.severity === 'warning') ? 'warn' : 'info'} title={t('stream_safe.findings_title')}>
      {#if snapshot.findings.length === 0}{t('stream_safe.no_findings')}{/if}
      {#each snapshot.findings as finding}
        <p><strong>{t(finding.code)}</strong> — {t(`stream_safe.action.${finding.action}`)}</p>
        {#if finding.action === 'disable_voice_monitor' || finding.action === 'disable_soundboard_monitor'}
          <Button size="sm" variant="soft" disabled={streamSafe.busy} onclick={() => void streamSafeUi.fix(finding.action)}>{t(`stream_safe.fix_${finding.action}`)}</Button>
        {:else if finding.action === 'inspect_cable' || finding.action === 'retry_exclusive'}
          <a href="/device">{t('stream_safe.open_device')}</a>
        {:else}
          <Button size="sm" variant="soft" onclick={() => void openSettings()}>{t('stream_safe.open_windows')}</Button>
        {/if}
      {/each}
      {#if settingsMessage}<p role="status">{t('stream_safe.windows_manual')}</p>{/if}
      {#if snapshot.communications_virtual === null || snapshot.default_output_virtual === null || snapshot.listen === null}{t('stream_safe.incomplete')}{/if}
    </Callout>
    <h2>{t('stream_safe.sessions_title')}</h2>
    <p>{t('stream_safe.communications_help')}</p>
    {#if snapshot.session_error}<Callout variant="warn" title={t('stream_safe.session_error')}>{t('stream_safe.unknown_body')}</Callout>{/if}
    {#if !snapshot.sessions_complete}<p>{t('stream_safe.sessions_incomplete')}</p>{/if}
    {#if sessions.length === 0}<p>{t('stream_safe.no_sessions')}</p>{/if}
    <CardGrid items={sessions} label={t('stream_safe.sessions_title')}>
      {#snippet item(session)}
        <div class="session-card">
        <CardTile name={sessionName(session, t('stream_safe.unknown_app'))} quiet hint={session.endpoint_name} progress={Math.max(0, Math.min(1, session.level))} progressLabel={t('stream_safe.level')}>
          {#snippet glyph()}<SessionGlyph bytes={session.icon_png} />{/snippet}
          {#snippet meta()}{session.endpoint_name} · {Math.round(session.level * 100)}%{/snippet}
        </CardTile>
        {#if isBuiltInCommunications(session.executable)}
          <p>{t('stream_safe.communications_builtin')}</p>
        {:else if canMarkCommunications(session.executable)}
          <label class="communications-choice">
            <input type="checkbox" checked={isCommunicationsApp(session.executable, streamSafe.communications ?? [])} disabled={streamSafe.busy || streamSafe.communications === null} onchange={(event) => void markSession(event, session.executable!)} />
            {t('stream_safe.communications_mark')} <span class="executable">({executableName(session.executable)})</span>
          </label>
        {:else}
          <p>{t('stream_safe.communications_unavailable')}</p>
        {/if}
        </div>
      {/snippet}
    </CardGrid>
  {/if}
</div>
<style>
  .mixer { display: grid; gap: var(--s-4); }
  .info { font-size: var(--fs-lg); cursor: pointer; }
  select { margin-left: var(--s-2); color: var(--ink); background: var(--surface); }
  p { line-height: 1.4; }
  .communications-choice { display: flex; align-items: center; gap: var(--s-2); padding: var(--s-2); flex-wrap: wrap; }
  .session-card p { padding: var(--s-2); }
  .executable { overflow-wrap: anywhere; }
</style>
