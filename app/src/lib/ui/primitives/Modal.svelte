<script lang="ts">
  import type { Snippet } from "svelte";
  import type { Hue } from "../hue";
  import type { DismissReason } from "../layer/layers";
  import Sheet from "./Sheet.svelte";

  type Size = "sm" | "md" | "lg";

  interface Props {
    open?: boolean;
    title?: string;
    label?: string;
    closeLabel?: string;
    hue?: Hue;
    size?: Size;
    role?: "dialog" | "alertdialog";
    dismissible?: boolean;
    initialFocus?: HTMLElement | (() => HTMLElement | null | undefined) | null;
    onclose?: (reason: DismissReason | "button") => void;
    header?: Snippet;
    footer?: Snippet;
    children: Snippet;
  }

  const WIDTHS: Record<Size, string> = { sm: "380px", md: "520px", lg: "760px" };

  let { open = $bindable(false), size = "md", ...rest }: Props = $props();
</script>

<Sheet bind:open placement="center" width={WIDTHS[size]} {...rest} />
