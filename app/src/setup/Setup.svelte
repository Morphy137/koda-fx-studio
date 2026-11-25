<script lang="ts">
  // The wizard window: a custom title bar, Koda on the left and the current screen on the right.
  import { onMount } from "svelte";
  import { getLocale, setLocale, t, type Locale } from "$lib/i18n/index.svelte";
  import { Icon, SegmentedControl, Spinner, press } from "$lib/ui";
  import * as api from "./api";
  import Dialogs from "./Dialogs.svelte";
  import Mascot, { type Mood } from "./Mascot.svelte";
  import Cancelled from "./screens/Cancelled.svelte";
  import Done from "./screens/Done.svelte";
  import ErrorScreen from "./screens/ErrorScreen.svelte";
  import Maintenance from "./screens/Maintenance.svelte";
  import Options from "./screens/Options.svelte";
  import ProgressScreen from "./screens/ProgressScreen.svelte";
  import Removed from "./screens/Removed.svelte";
  import Uninstall from "./screens/Uninstall.svelte";
  import Welcome from "./screens/Welcome.svelte";
  import { wizard, type Screen } from "./wizard.svelte";

  const MOODS: Record<Screen, Mood> = {
    loading: "happy",
    welcome: "wave",
    options: "happy",
    progress: "busy",
    done: "party",
    maintenance: "happy",
    uninstall: "sad",
    removed: "wave",
    cancelled: "sad",
    error: "sad",
  };

  const languages = [
    { value: "en", label: "EN" },
    { value: "es", label: "ES" },
  ];

  let locale = $state<string>(getLocale());

  $effect(() => {
    locale = getLocale();
  });

  onMount(() => {
    void wizard.start();
  });
</script>

<svelte:head>
  <title>{t("setup.window.title")}</title>
</svelte:head>

<div class="window">
  <header class="titlebar" data-tauri-drag-region>
    <span class="brand" data-tauri-drag-region>
      <Icon name="microphone" size={16} />
      <span class="display-sm" data-tauri-drag-region>{t("setup.window.title")}</span>
    </span>
    <SegmentedControl
      class="lang"
      size="sm"
      options={languages}
      value={locale}
      aria-label={t("setup.window.language")}
      onchange={(value) => setLocale(value as Locale)}
    />
    <div class="controls">
      <button class="control" use:press aria-label={t("setup.window.minimize")} onclick={() => void api.minimize()}>
        <Icon name="window-minimize" size={16} />
      </button>
      <button
        class="control close"
        use:press
        aria-label={t("setup.window.close")}
        disabled={wizard.screen === "progress" && !wizard.cancellable && !wizard.completed}
        onclick={() => wizard.requestClose()}
      >
        <Icon name="window-close" size={16} />
      </button>
    </div>
  </header>

  <div class="body">
    <aside class="stage" data-tauri-drag-region>
      <Mascot mood={MOODS[wizard.screen]} />
      <p class="tagline display" data-tauri-drag-region>{t("app.title")}</p>
    </aside>

    <main class="content">
      {#key wizard.screen}
        <div class="screen">
          {#if wizard.screen === "loading"}
            <div class="loading"><Spinner size={28} /></div>
          {:else if wizard.screen === "welcome"}
            <Welcome />
          {:else if wizard.screen === "options"}
            <Options />
          {:else if wizard.screen === "progress"}
            <ProgressScreen />
          {:else if wizard.screen === "done"}
            <Done />
          {:else if wizard.screen === "maintenance"}
            <Maintenance />
          {:else if wizard.screen === "uninstall"}
            <Uninstall />
          {:else if wizard.screen === "removed"}
            <Removed />
          {:else if wizard.screen === "cancelled"}
            <Cancelled />
          {:else if wizard.screen === "error"}
            <ErrorScreen />
          {/if}
        </div>
      {/key}
    </main>
  </div>

  <Dialogs />
</div>

<style>
  :global(html),
  :global(body) {
    height: 100%;
    margin: 0;
    overflow: hidden;
    user-select: none;
    /* The window is transparent: only the rounded frame below is painted. */
    background: transparent;
  }

  .window {
    display: grid;
    grid-template-rows: 44px 1fr;
    height: 100vh;
    background: var(--bg);
    color: var(--ink);
    font-family: var(--font-body);
    border: 2px solid var(--line);
    border-radius: var(--window-radius);
    overflow: hidden;
    box-sizing: border-box;
    --window-radius: var(--r-md);
  }

  .titlebar {
    display: flex;
    align-items: center;
    gap: var(--s-3);
    padding: 0 var(--s-2) 0 var(--s-4);
    border-bottom: 2px solid var(--line);
  }

  .brand {
    display: inline-flex;
    align-items: center;
    gap: var(--s-2);
    flex: 1;
    color: var(--ink-soft);
  }

  /* A slim pill sized like the window buttons, so it reads as part of the title bar. */
  .titlebar :global(.lang) {
    --height: 26px;
    --inset: 3px;
  }

  .titlebar :global(.lang .segment) {
    min-width: 0;
    padding: 0 var(--s-2);
    font-size: var(--fs-xs);
  }

  .controls {
    display: flex;
    gap: var(--s-1);
  }

  .control {
    display: grid;
    place-items: center;
    width: 34px;
    height: 30px;
    border: 0;
    border-radius: var(--r-sm);
    background: transparent;
    color: var(--ink-soft);
    cursor: pointer;
  }

  .control:hover:not(:disabled) {
    background: var(--surface);
    color: var(--ink);
  }

  .control.close:hover:not(:disabled) {
    background: var(--red);
    color: var(--on-red);
  }

  .control:disabled {
    opacity: 0.35;
    cursor: default;
  }

  .body {
    display: grid;
    grid-template-columns: 260px 1fr;
    min-height: 0;
  }

  .stage {
    display: grid;
    align-content: center;
    justify-items: center;
    gap: var(--s-5);
    background:
      radial-gradient(circle at 50% 42%, color-mix(in srgb, var(--accent) 22%, transparent) 0 38%, transparent 39%),
      var(--surface);
    border-right: 2px solid var(--line);
  }

  .tagline {
    margin: 0;
    letter-spacing: 0.12em;
    color: var(--ink);
  }

  .content {
    position: relative;
    min-height: 0;
    overflow: hidden;
  }

  .screen {
    height: 100%;
    box-sizing: border-box;
    padding: var(--s-6) var(--s-6) var(--s-5);
    animation: enter var(--dur-3, 220ms) var(--ease-out, ease-out);
  }

  .loading {
    display: grid;
    place-items: center;
    height: 100%;
  }

  @keyframes enter {
    from {
      opacity: 0;
      transform: translateX(14px);
    }
    to {
      opacity: 1;
      transform: none;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .screen {
      animation: none;
    }
  }
</style>
