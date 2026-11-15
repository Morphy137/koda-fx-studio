<script lang="ts">
  // The designed placeholder for a feature that arrives in a later phase: the destination's icon
  // and hue, one line about what it will do and a "coming soon" badge. No pretend controls.
  import { t } from "$lib/i18n/index.svelte";
  import PageHeader from "$lib/shell/PageHeader.svelte";
  import { NAV_ITEMS } from "$lib/shell/nav";
  import { Badge, EmptyState, Panel } from "$lib/ui";

  interface Props {
    /** Id of the navigation destination (`effects`, `soundboard`, `mixer`). */
    id: string;
  }

  let { id }: Props = $props();

  const item = $derived(NAV_ITEMS.find((candidate) => candidate.id === id));
</script>

{#if item}
  <div class="soon">
    <PageHeader title={t(item.labelKey)} icon={item.icon} hue={item.hue} />
    <Panel padding="lg">
      <EmptyState icon={item.icon} hue={item.hue} title={t(`soon.${id}.title`)} description={t(`soon.${id}.description`)}>
        {#snippet action()}
          <Badge hue={item.hue} icon="clock">{t("soon.badge")}</Badge>
        {/snippet}
      </EmptyState>
    </Panel>
  </div>
{/if}

<style>
  .soon {
    display: grid;
    gap: var(--s-5);
  }
</style>
