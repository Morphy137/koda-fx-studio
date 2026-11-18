<script lang="ts">
  // An ⓘ button that opens the shared info popover: the place for explanatory notes, so the cards
  // stay compact instead of showing the text permanently.
  import type { Snippet } from "svelte";
  import { t } from "$lib/i18n/index.svelte";
  import { IconButton, InfoPopover } from "$lib/ui";

  interface Props {
    /** Heading of the popover and part of the button's accessible name. */
    title: string;
    children: Snippet;
  }

  let { title, children }: Props = $props();

  let anchor = $state<HTMLButtonElement | undefined>(undefined);
  let open = $state(false);
  const label = $derived(t("presets.info_label", { name: title }));
</script>

<IconButton
  bind:ref={anchor}
  icon="info"
  size="sm"
  variant="ghost"
  hue="neutral"
  {label}
  aria-expanded={open}
  aria-haspopup="dialog"
  onclick={() => (open = !open)}
/>
<InfoPopover bind:open anchor={anchor ?? null} {label} {title}>{@render children()}</InfoPopover>
