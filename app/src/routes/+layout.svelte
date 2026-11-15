<script lang="ts">
  import "$lib/ui/tokens.css";
  import "$lib/ui/base.css";
  import type { Snippet } from "svelte";
  import { page } from "$app/state";
  import { app } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { toast } from "$lib/ui";
  import AppShell from "$lib/shell/AppShell.svelte";
  import GlobalContextMenu from "$lib/shell/GlobalContextMenu.svelte";

  interface Props {
    children: Snippet;
  }

  /** The developer galleries are self-contained pages: no shell, no backend. */
  const GALLERY_ROOT = "/dev";

  let { children }: Props = $props();

  const isGallery = $derived.by(() => {
    const pathname: string = page.url.pathname;
    return pathname === GALLERY_ROOT || pathname.startsWith(`${GALLERY_ROOT}/`);
  });

  $effect(() => {
    if (!isGallery) void app.start();
  });

  $effect(() => () => app.stop());

  // Toast labels follow the language.
  $effect(() => {
    toast.configure({ dismissLabel: t("common.dismiss"), regionLabel: t("common.notifications") });
  });
</script>

<svelte:head>
  <title>{t("app.title")}</title>
</svelte:head>

{#if isGallery}
  {@render children()}
{:else}
  <AppShell>{@render children()}</AppShell>
{/if}

<GlobalContextMenu />
