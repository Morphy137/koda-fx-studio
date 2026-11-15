<script lang="ts">
  // Placeholder shown until the parameters have loaded: a row of tiles and an editor panel.
  import { t } from "$lib/i18n/index.svelte";
  import { Skeleton } from "$lib/ui";

  const TILE_COUNT = 9;
</script>

<div class="skeleton" aria-busy="true" aria-label={t("audio.chain.loading")}>
  <div class="tiles">
    {#each { length: TILE_COUNT } as _, index (index)}
      <Skeleton width="90px" height="100px" radius="var(--r-md)" />
    {/each}
  </div>
  <Skeleton height="380px" radius="var(--r-xl)" />
</div>

<style>
  .skeleton {
    display: grid;
    gap: var(--s-6);
  }

  .tiles {
    display: flex;
    gap: var(--s-3);
    overflow: hidden;
  }

  .tiles :global(*) {
    flex: none;
  }
</style>
