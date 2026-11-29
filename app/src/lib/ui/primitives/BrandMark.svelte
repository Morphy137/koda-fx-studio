<script lang="ts">
  // The app logo, with the geometry and colours of `src-tauri/icons/source.svg`. It keeps its own
  // colours in every theme. At 32 px and below the track and the waveform are left out, like in
  // the small renders of the icon.

  interface Props {
    size: number;
  }

  let { size }: Props = $props();

  const DETAIL_ABOVE_PX = 32;
  const detailed = $derived(size > DETAIL_ABOVE_PX);
</script>

<svg class="brand-mark" viewBox="9 9 110 112" width={size} height={size} aria-hidden="true">
  <rect x="10" y="18" width="108" height="102" rx="28" fill="#d9c49c" />
  <rect x="10" y="10" width="108" height="102" rx="28" fill="#f7ebd3" />
  <g fill="none" stroke-linecap="round">
    {#if detailed}
      <path d="M40 86A34 34 0 1 1 88 86" stroke="#e6d5b3" stroke-width="7" />
    {/if}
    <path d="M40 86A34 34 0 0 1 81 32.6" stroke="#d9670f" stroke-width="7" />
  </g>
  <circle cx="64" cy="62" r="23" fill="#2e3d55" />
  <circle cx="64" cy="60" r="19" fill="#1d2a3d" />
  <g fill="none" stroke-linecap="round">
    <path d="M64 60l8-14" stroke="#f7ebd3" stroke-width="5" />
    {#if detailed}
      <path d="M52 100h4M60 96v8M64 94v12M68 96v8M72 100h4" stroke="#d9670f" stroke-width="3" />
    {/if}
  </g>
</svg>

<style>
  .brand-mark {
    display: block;
  }
</style>
