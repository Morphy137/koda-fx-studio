<script lang="ts">
  import type { Snippet } from "svelte";
  import type { Hue } from "../hue";
  import type { DismissReason } from "../layer/layers";
  import Sheet from "./Sheet.svelte";

  interface Props {
    open?: boolean;
    side?: "left" | "right";
    title?: string;
    label?: string;
    closeLabel?: string;
    hue?: Hue;
    /** CSS width of the sheet. */
    width?: string;
    dismissible?: boolean;
    initialFocus?: HTMLElement | (() => HTMLElement | null | undefined) | null;
    onclose?: (reason: DismissReason | "button") => void;
    header?: Snippet;
    footer?: Snippet;
    children: Snippet;
  }

  const DEFAULT_WIDTH = "420px";

  let { open = $bindable(false), side = "right", width = DEFAULT_WIDTH, ...rest }: Props = $props();
</script>

<Sheet bind:open placement={side} {width} {...rest} />
