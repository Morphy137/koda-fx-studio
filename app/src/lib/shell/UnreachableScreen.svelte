<script lang="ts">
  // Friendly state for a backend that does not answer: in a plain browser build there is none to
  // reach; in the desktop app the engine service may have failed to come up.
  import { app } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Button, EmptyState } from "$lib/ui";

  const inBrowser = $derived(app.mode === "none");
</script>

<div class="unreachable">
  <EmptyState
    icon="usb"
    hue="warn"
    title={t("shell.unreachable.title")}
    description={inBrowser ? t("shell.unreachable.browser") : t("shell.unreachable.engine")}
  >
    {#snippet action()}
      {#if !inBrowser}
        <Button icon="refresh" onclick={() => void app.retry()}>{t("common.retry")}</Button>
      {/if}
    {/snippet}
  </EmptyState>
</div>

<style>
  .unreachable {
    display: grid;
    place-items: center;
    height: 100%;
    min-height: 320px;
  }
</style>
