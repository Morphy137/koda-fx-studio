<script lang="ts">
  // Minimise, maximise/restore and close for the undecorated window.
  import { onMount } from "svelte";
  import { t } from "$lib/i18n/index.svelte";
  import { Icon, press, type IconName } from "$lib/ui";
  import { tip } from "./tip";
  import { closeWindow, minimizeWindow, toggleMaximizeWindow, watchMaximized } from "./desktop-window";

  const ICON_SIZE = 18;

  let maximized = $state(false);

  onMount(() => {
    let stop: (() => void) | undefined;
    void watchMaximized((value) => (maximized = value)).then((unlisten) => (stop = unlisten));
    return () => stop?.();
  });

  const buttons = $derived<{ id: string; icon: IconName; label: string; danger?: boolean; run: () => void }[]>([
    { id: "minimize", icon: "window-minimize", label: t("titlebar.minimize"), run: () => void minimizeWindow() },
    {
      id: "maximize",
      icon: maximized ? "window-restore" : "window-maximize",
      label: maximized ? t("titlebar.restore") : t("titlebar.maximize"),
      run: () => void toggleMaximizeWindow(),
    },
    { id: "close", icon: "window-close", label: t("titlebar.close"), danger: true, run: () => void closeWindow() },
  ]);
</script>

<div class="controls">
  {#each buttons as button (button.id)}
    <button
      type="button"
      class={["control", button.danger && "danger"]}
      aria-label={button.label}
      onclick={button.run}
      use:press
      {@attach tip({ text: button.label, placement: "bottom" })}
    >
      <Icon name={button.icon} size={ICON_SIZE} />
    </button>
  {/each}
</div>

<style>
  .controls {
    display: inline-flex;
    align-items: center;
    gap: var(--s-1);
    margin-inline-start: var(--s-2);
  }

  .control {
    display: grid;
    place-items: center;
    width: 36px;
    height: 28px;
    border-radius: var(--r-pill);
    color: var(--on-sunken-soft);
    transition:
      background-color var(--dur-2) var(--ease-out),
      color var(--dur-2) var(--ease-out),
      transform var(--dur-3) var(--ease-spring);
  }

  .control:hover {
    background: var(--sunken-2);
    color: var(--on-sunken);
    transform: translateY(-1px);
  }

  .control:global([data-pressed="true"]) {
    transform: scale(0.88);
  }

  .danger:hover {
    background: var(--danger);
    color: var(--on-danger);
  }

  .control :global(svg) {
    transition: transform var(--dur-3) var(--ease-spring);
  }

  .control:hover :global(svg) {
    transform: scale(1.12);
  }
</style>
