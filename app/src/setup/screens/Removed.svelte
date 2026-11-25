<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  import { Button } from "$lib/ui";
  import { quit } from "../api";
  import { wizard } from "../wizard.svelte";
  import ScreenLayout from "./ScreenLayout.svelte";
</script>

<ScreenLayout
  title={t("setup.removed.title")}
  subtitle={wizard.deleteData ? t("setup.removed.deleted") : t("setup.removed.kept")}
>
  {#snippet actions()}
    <Button size="lg" onclick={() => void quit()}>{t("setup.removed.close")}</Button>
  {/snippet}
</ScreenLayout>
