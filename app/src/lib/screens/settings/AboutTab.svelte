<script lang="ts">
  // About: the app mark, its version, the quit button, "run setup again" / "replay tour", the local diagnostics (logs folder and
  // a copyable report; nothing is sent anywhere) and, in development builds only, the
  // component galleries.
  import { goto } from "$app/navigation";
  import { app } from "$lib/audio";
  import { audioApi } from "$lib/audio/api";
  import { attempt } from "$lib/audio/errors";
  import { t } from "$lib/i18n/index.svelte";
  import { firstRun } from "$lib/setup/first-run.svelte";
  import { Button, Icon, Panel, toast } from "$lib/ui";

  const MARK_SIZE = 40;
  const GALLERIES = [
    { href: "/dev/primitives", labelKey: "settings.about.gallery_primitives" },
    { href: "/dev/audio", labelKey: "settings.about.gallery_audio" },
  ];
  const showGalleries = import.meta.env.DEV;

  async function openLogs() {
    const result = await attempt(() => audioApi.diagnosticsOpenLogs());
    if (!result.ok) toast.danger(t("settings.about.diagnostics.open_logs_failed"));
  }

  async function copyReport() {
    const report = await attempt(() => audioApi.diagnosticsReport());
    if (!report.ok) {
      toast.danger(t("settings.about.diagnostics.copy_failed"));
      return;
    }
    try {
      await navigator.clipboard.writeText(report.value);
      toast.ok(t("settings.about.diagnostics.copied"));
    } catch {
      toast.danger(t("settings.about.diagnostics.copy_failed"));
    }
  }
</script>

<div class="tab">
  <Panel padding="lg">
    <div class="identity">
      <span class="mark" aria-hidden="true"><Icon name="microphone" size={MARK_SIZE} /></span>
      <div>
        <h2 class="display-lg">{t("app.title")}</h2>
        <p class="text-soft">{t("app.subtitle")}</p>
        {#if app.version}<p class="version mono">{t("app.version", { version: app.version })}</p>{/if}
      </div>
    </div>
    <div class="actions">
      <Button hue="danger" icon="power" onclick={() => void app.quit()}>{t("settings.about.quit")}</Button>
    </div>
  </Panel>

  <Panel padding="lg" tone="surface-2">
    <h3 class="display heading">{t("setup.settings.title")}</h3>
    <p class="hint text-soft">{t("setup.settings.hint")}</p>
    <div class="links">
      <Button variant="soft" icon="refresh" onclick={() => void firstRun.restartSetup()}>{t("setup.settings.run_setup")}</Button>
      <Button variant="soft" icon="play" onclick={() => void firstRun.replayTour()}>{t("setup.settings.replay_tour")}</Button>
    </div>
  </Panel>

  <Panel padding="lg" tone="surface-2">
    <h3 class="display heading">{t("settings.about.diagnostics.title")}</h3>
    <p class="hint text-soft">{t("settings.about.diagnostics.hint")}</p>
    <div class="links">
      <Button variant="soft" icon="folder-open" onclick={() => void openLogs()}>{t("settings.about.diagnostics.open_logs")}</Button>
      <Button variant="soft" icon="copy" onclick={() => void copyReport()}>{t("settings.about.diagnostics.copy_report")}</Button>
    </div>
  </Panel>

  {#if showGalleries}
    <Panel padding="lg" tone="surface-2">
      <h3 class="display heading">{t("settings.about.dev")}</h3>
      <div class="links">
        {#each GALLERIES as gallery (gallery.href)}
          <Button variant="soft" icon="arrow-right" onclick={() => void goto(gallery.href)}>{t(gallery.labelKey)}</Button>
        {/each}
      </div>
    </Panel>
  {/if}
</div>

<style>
  .tab {
    display: grid;
    gap: var(--s-4);
    max-width: 560px;
  }

  .identity {
    display: flex;
    align-items: center;
    gap: var(--s-4);
  }

  .mark {
    display: grid;
    flex: none;
    place-items: center;
    width: 88px;
    height: 88px;
    border-radius: var(--r-xl);
    background: var(--accent);
    color: var(--on-accent);
    box-shadow: 0 var(--lift-3) 0 var(--accent-deep);
    transform: rotate(-5deg);
  }

  .version {
    margin-top: var(--s-1);
    color: var(--ink-soft);
    font-size: var(--fs-sm);
  }

  .actions {
    margin-top: var(--s-5);
  }

  .heading {
    margin-bottom: var(--s-3);
  }

  .hint {
    margin-bottom: var(--s-3);
    font-size: var(--fs-sm);
  }

  .links {
    display: flex;
    flex-wrap: wrap;
    gap: var(--s-3);
  }
</style>
