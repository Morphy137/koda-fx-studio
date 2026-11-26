<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  import { Button, Icon, type IconName } from "$lib/ui";
  import { wizard } from "../wizard.svelte";
  import ScreenLayout from "./ScreenLayout.svelte";

  const FEATURES: { icon: IconName; key: string; hue: "blue" | "purple" | "green" }[] = [
    { icon: "denoise", key: "setup.welcome.feature_clean", hue: "blue" },
    { icon: "wand", key: "setup.welcome.feature_fx", hue: "purple" },
    { icon: "pads", key: "setup.welcome.feature_pads", hue: "green" },
  ];
</script>

<ScreenLayout title={t("setup.welcome.hello")} subtitle={t("setup.welcome.pitch")}>
  <ul class="features">
    {#each FEATURES as feature (feature.key)}
      <li>
        <span class="badge" style:background="var(--{feature.hue})" style:color="var(--on-{feature.hue})"><Icon name={feature.icon} size={20} /></span>
        <span>{t(feature.key)}</span>
      </li>
    {/each}
  </ul>
  <p class="meta">
    {t("setup.welcome.version", { version: wizard.info?.version ?? "", size: wizard.info?.needed_mb ?? "" })}
  </p>

  {#snippet actions()}
    <Button variant="ghost" hue="neutral" onclick={() => wizard.go("options")}>{t("setup.welcome.options")}</Button>
    <Button size="lg" iconEnd="arrow-right" loading={wizard.busy} onclick={() => void wizard.installFresh()}>
      {t("setup.welcome.start")}
    </Button>
  {/snippet}
</ScreenLayout>

<style>
  .features {
    display: grid;
    gap: var(--s-3);
    margin: var(--s-2) 0 0;
    padding: 0;
    list-style: none;
  }

  li {
    display: flex;
    align-items: center;
    gap: var(--s-3);
    font-size: var(--fs-lg);
    font-weight: 600;
  }

  .badge {
    display: grid;
    place-items: center;
    width: 38px;
    height: 38px;
    border-radius: var(--r-md);
    box-shadow: 0 var(--lift-1) 0 var(--shadow-color);
  }

  .meta {
    margin: 0;
    color: var(--ink-faint);
    font-size: var(--fs-sm);
  }
</style>
