<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  import { Button } from "$lib/ui";
  import { quit } from "../api";
  import ScreenLayout from "./ScreenLayout.svelte";
</script>

<ScreenLayout title={t("setup.cancelled.title")} subtitle={t("setup.cancelled.body")}>
  {#snippet actions()}
    <Button size="lg" onclick={() => void quit()}>{t("setup.cancelled.close")}</Button>
  {/snippet}
</ScreenLayout>
