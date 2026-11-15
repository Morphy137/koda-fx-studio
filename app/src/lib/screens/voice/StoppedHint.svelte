<script lang="ts">
  // Shown while the engine is stopped: settings are still editable (they are stored and applied
  // on start), the meters are idle, and a key starts the engine.
  import { engine } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Button, Icon } from "$lib/ui";

  interface Props {
    /** Replaces the default text, for screens whose controls behave differently while stopped. */
    message?: string;
  }

  const ICON_SIZE = 20;

  let { message }: Props = $props();
</script>

<div class="hint" role="status">
  <Icon name="power" size={ICON_SIZE} />
  <p>{message ?? t("voice.stopped.hint")}</p>
  <Button size="sm" hue="green" icon="play" loading={engine.busy} onclick={() => void engine.start()}>
    {t("common.start")}
  </Button>
</div>

<style>
  .hint {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-3);
    padding: var(--s-2) var(--s-2) var(--s-2) var(--s-4);
    border-radius: var(--r-pill);
    background: var(--surface);
    color: var(--ink-soft);
  }

  p {
    flex: 1;
    min-width: 0;
    font-size: var(--fs-md);
  }
</style>
