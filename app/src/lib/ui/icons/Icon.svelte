<script lang="ts">
  import type { SVGAttributes } from "svelte/elements";
  import { ICONS, type IconName, type IconShape } from "./shapes";

  interface Props extends Omit<SVGAttributes<SVGSVGElement>, "name"> {
    name: IconName;
    /** Pixel size of the square icon. */
    size?: number;
    /** Accessible name; leave empty for decorative icons (hidden from assistive tech). */
    label?: string;
  }

  const DEFAULT_SIZE = 20;
  /** Outline added to solid shapes so their corners read as rounded. */
  const SOLID_OUTLINE = 1.5;
  const LINE_WIDTH = 2;

  let { name, size = DEFAULT_SIZE, label, class: className, ...rest }: Props = $props();

  const shape = $derived<IconShape>(ICONS[name]);
</script>

<svg
  class={["icon", className]}
  viewBox="0 0 24 24"
  width={size}
  height={size}
  fill="none"
  role={label ? "img" : undefined}
  aria-label={label || undefined}
  aria-hidden={label ? undefined : true}
  focusable="false"
  {...rest}
>
  {#if shape.fill}
    <path
      d={shape.fill}
      fill="currentColor"
      stroke="currentColor"
      stroke-width={SOLID_OUTLINE}
      stroke-linejoin="round"
      stroke-linecap="round"
    />
  {/if}
  {#if shape.stroke}
    <path
      d={shape.stroke}
      stroke="currentColor"
      stroke-width={LINE_WIDTH}
      stroke-linecap="round"
      stroke-linejoin="round"
    />
  {/if}
</svg>

<style>
  .icon {
    flex: none;
    display: inline-block;
    vertical-align: middle;
  }
</style>
