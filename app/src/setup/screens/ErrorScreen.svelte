<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  import { Button, Callout } from "$lib/ui";
  import { openLog, quit } from "../api";
  import { errorMessage } from "../messages";
  import { wizard } from "../wizard.svelte";
  import ScreenLayout from "./ScreenLayout.svelte";
</script>

<ScreenLayout title={t("setup.error.title")}>
  {#if wizard.error}
    <Callout variant="danger">{errorMessage(wizard.error)}</Callout>
  {/if}
  <p class="log">{t("setup.error.log_hint", { path: wizard.info?.log_path ?? "" })}</p>

  {#snippet actions()}
    <Button variant="ghost" hue="neutral" onclick={() => void quit()}>{t("setup.error.close")}</Button>
    <Button variant="soft" hue="neutral" icon="search" onclick={() => void openLog()}>
      {t("setup.error.open_log")}
    </Button>
    {#if wizard.canRetry}
      <Button size="lg" icon="refresh" onclick={() => wizard.retryFailed()}>{t("setup.error.retry")}</Button>
    {/if}
  {/snippet}
</ScreenLayout>

<style>
  .log {
    margin: 0;
    color: var(--ink-soft);
    font-size: var(--fs-sm);
    word-break: break-all;
    user-select: text;
  }
</style>
