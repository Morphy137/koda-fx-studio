<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  import { Button, RadioGroup } from "$lib/ui";
  import { wizard } from "../wizard.svelte";
  import ScreenLayout from "./ScreenLayout.svelte";

  const options = $derived([
    { value: "keep", label: t("setup.uninstall.keep"), description: t("setup.uninstall.keep_hint") },
    { value: "delete", label: t("setup.uninstall.delete"), description: t("setup.uninstall.delete_hint") },
  ]);
</script>

<ScreenLayout title={t("setup.uninstall.title")} subtitle={t("setup.uninstall.subtitle")}>
  <RadioGroup
    {options}
    value={wizard.deleteData ? "delete" : "keep"}
    onchange={(value) => (wizard.deleteData = value === "delete")}
  />

  {#snippet actions()}
    <Button variant="ghost" hue="neutral" icon="arrow-left" onclick={() => wizard.go("maintenance")}>
      {t("setup.uninstall.back")}
    </Button>
    <Button size="lg" hue="danger" icon="trash" onclick={() => wizard.uninstall()}>
      {t("setup.uninstall.confirm")}
    </Button>
  {/snippet}
</ScreenLayout>
