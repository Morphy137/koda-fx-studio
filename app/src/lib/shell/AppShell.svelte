<script lang="ts">
  // The application frame: title bar on top, sidebar on the left and the routed page in a custom
  // scroll area with an animated page transition. While the stores initialise it shows the
  // loading screen, and a friendly state when the backend does not answer.
  import type { Snippet } from "svelte";
  import { afterNavigate, goto } from "$app/navigation";
  import { page } from "$app/state";
  import { app, engine, preferences } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import AppearanceDialog from "$lib/screens/cards/AppearanceDialog.svelte";
  import PresetNameModal from "$lib/screens/presets/PresetNameModal.svelte";
  import SetupWizard from "$lib/setup/SetupWizard.svelte";
  import TourOverlay from "$lib/setup/TourOverlay.svelte";
  import { ScrollArea, fade, flyIn, tokenMs } from "$lib/ui";
  import LoadingScreen from "./LoadingScreen.svelte";
  import Sidebar from "./Sidebar.svelte";
  import TitleBar from "./TitleBar.svelte";
  import UnreachableScreen from "./UnreachableScreen.svelte";
  import { handleGlobalShortcut } from "./shortcuts";

  interface Props {
    children: Snippet;
  }

  const ENTER_DISTANCE_PX = 14;
  const MAIN_ID = "main";

  let { children }: Props = $props();

  let viewport: HTMLDivElement | undefined = $state();
  let main: HTMLElement | undefined = $state();

  afterNavigate((navigation) => {
    if (viewport && !page.url.hash) viewport.scrollTop = 0;
    // Hand focus to the new page when focus is outside both main content and sidebar.
    if (navigation.type === "enter" || !main) return;
    const active = document.activeElement;
    if (active instanceof Element && (main.contains(active) || active.closest(".sidebar"))) return;
    main.focus({ preventScroll: true });
  });

  function onKeydown(event: KeyboardEvent) {
    if (app.phase !== "ready") return;
    handleGlobalShortcut(event, {
      toggleMute: () => void engine.toggleMuted(),
      toggleSidebar: () => preferences.setSidebarCollapsed(!preferences.sidebarCollapsed),
      navigate: (path) => void goto(path),
    });
  }
</script>

<svelte:window onkeydown={onKeydown} />

<div class="app">
  <a class="skip sr-only" href="#{MAIN_ID}">{t("shell.skip")}</a>
  <TitleBar />
  {#if app.phase === "ready"}
    <Sidebar />
  {/if}
  <main id={MAIN_ID} class="main" bind:this={main} tabindex="-1">
    {#if app.phase === "loading"}
      <LoadingScreen />
    {:else if app.phase === "unreachable"}
      <UnreachableScreen />
    {:else}
      <ScrollArea bind:viewport class="scroller" label={t("shell.content")}>
        <div class="stack">
          {#key page.url.pathname}
            <div
              class="page"
              in:flyIn={{ y: ENTER_DISTANCE_PX, duration: tokenMs("--dur-2"), delay: tokenMs("--dur-1") }}
              out:fade={{ duration: tokenMs("--dur-1") }}
              onoutrostart={(event) => event.currentTarget.classList.add("leaving")}
              onoutroend={(event) => event.currentTarget.classList.remove("leaving")}
            >
              {@render children()}
            </div>
          {/key}
        </div>
      </ScrollArea>
    {/if}
  </main>
</div>

<PresetNameModal />
<AppearanceDialog />
{#if app.phase === "ready"}
  <SetupWizard />
  <TourOverlay />
{/if}

<style>
  .app {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    grid-template-rows: var(--titlebar-height) minmax(0, 1fr);
    grid-template-areas:
      "titlebar titlebar"
      "sidebar main";
    height: 100vh;
    overflow: hidden;
    background: var(--bg);
  }

  .skip:focus {
    position: fixed;
    top: var(--s-2);
    left: var(--s-2);
    z-index: 5000;
    width: auto;
    height: auto;
    margin: 0;
    padding: var(--s-2) var(--s-4);
    clip-path: none;
    border-radius: var(--r-pill);
    background: var(--accent);
    color: var(--on-accent);
  }

  .main {
    grid-area: main;
    min-width: 0;
    min-height: 0;
    outline: none;
  }

  .main:focus {
    box-shadow: none;
  }

  .main :global(.scroller) {
    height: 100%;
  }

  .stack {
    display: grid;
    overflow-x: clip;
    padding: var(--s-4) var(--s-3) var(--s-6) var(--s-2);
  }

  .page {
    grid-area: 1 / 1;
    min-width: 0;
  }

  .page:global(.leaving) {
    pointer-events: none;
  }
</style>
