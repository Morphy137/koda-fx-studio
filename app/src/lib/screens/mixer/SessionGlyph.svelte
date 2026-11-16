<script lang="ts">
  import { Icon } from '$lib/ui';
  import { pngDataUrl } from './session-icon.js';
  let { bytes }: { bytes?: number[] | null } = $props();
  let failedSrc = $state<string | null>(null);
  const src = $derived(pngDataUrl(bytes));
</script>

{#if src && src !== failedSrc}
  <img {src} alt="" onerror={() => failedSrc = src} />
{:else}
  <Icon name="volume" size={22} />
{/if}

<style>
  img { width: 24px; height: 24px; object-fit: contain; }
</style>