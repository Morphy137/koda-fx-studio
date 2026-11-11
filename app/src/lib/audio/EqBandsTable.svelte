<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  import type { ChainStore } from "./chain.svelte";
  import ParamControl from "./ParamControl.svelte";
  import { groupBands, type ParamDescriptor } from "./params";

  interface Props {
    chain: ChainStore;
    params: ParamDescriptor[];
  }

  let { chain, params }: Props = $props();

  /** Columns of the table, left to right: the parameter name of each band and its heading key. */
  const COLUMNS = [
    { name: "enabled", heading: "audio.eq.col.enabled" },
    { name: "kind", heading: "audio.eq.col.kind" },
    { name: "frequency_hz", heading: "audio.eq.col.frequency" },
    { name: "gain_db", heading: "audio.eq.col.gain" },
    { name: "q", heading: "audio.eq.col.q" },
  ] as const;

  const bands = $derived([...groupBands(params).entries()].sort(([a], [b]) => a - b));
</script>

<table>
  <thead>
    <tr>
      <th scope="col">{t("audio.eq.band_heading")}</th>
      {#each COLUMNS as column (column.name)}
        <th scope="col">{t(column.heading)}</th>
      {/each}
    </tr>
  </thead>
  <tbody>
    {#each bands as [number, descriptors] (number)}
      <tr>
        <th scope="row">{t("audio.eq.band", { n: number })}</th>
        {#each COLUMNS as column (column.name)}
          {@const descriptor = descriptors.get(column.name)}
          <td>
            {#if descriptor}
              <ParamControl
                {descriptor}
                value={chain.values[descriptor.id]}
                compact
                onchange={(value) => chain.setParam(descriptor, value)}
              />
            {/if}
          </td>
        {/each}
      </tr>
    {/each}
  </tbody>
</table>

<style>
  table {
    border-collapse: collapse;
    font-size: 0.85rem;
  }

  th,
  td {
    padding: 0.2rem 0.5rem;
    text-align: left;
    font-weight: normal;
  }

  thead th {
    color: var(--muted);
  }

  tbody th {
    color: var(--text);
    white-space: nowrap;
  }
</style>
