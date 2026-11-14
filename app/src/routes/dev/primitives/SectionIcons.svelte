<script lang="ts">
  import Icon from "$lib/ui/icons/Icon.svelte";
  import { ICON_NAMES } from "$lib/ui/icons/shapes";
  import Panel from "$lib/ui/primitives/Panel.svelte";

  const ICON_SIZE = 28;
</script>

<Panel band="yellow">
  {#snippet header()}Icons ({ICON_NAMES.length}){/snippet}
  <div class="g-icons">
    {#each ICON_NAMES as name (name)}
      <div class="g-icon">
        <Icon {name} size={ICON_SIZE} />
        <span>{name}</span>
      </div>
    {/each}
  </div>
</Panel>
