<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  import { Button, Callout } from "$lib/ui";
  import { quit } from "../api";
  import { wizard } from "../wizard.svelte";
  import ScreenLayout from "./ScreenLayout.svelte";

  const MESSAGE_KEYS = {
    install: "setup.done.installed",
    update: "setup.done.updated",
    repair: "setup.done.repaired",
    uninstall: "setup.done.installed",
  } as const;
</script>

<ScreenLayout
  title={t("setup.done.title")}
  subtitle={t(MESSAGE_KEYS[wizard.job], { version: wizard.info?.version ?? "" })}
>
  <Callout variant="info" icon="info">{t("setup.done.first_run")}</Callout>

  {#snippet actions()}
    <Button variant="ghost" hue="neutral" onclick={() => void quit()}>{t("setup.done.close")}</Button>
    <Button size="lg" icon="play" onclick={() => void wizard.launchAndQuit()}>{t("setup.done.open")}</Button>
  {/snippet}
</ScreenLayout>
