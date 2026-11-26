<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  import { Icon, press, type IconName } from "$lib/ui";
  import { wizard } from "../wizard.svelte";
  import ScreenLayout from "./ScreenLayout.svelte";

  interface Action {
    id: string;
    icon: IconName;
    title: string;
    hint: string;
    hue: "blue" | "yellow" | "green" | "accent" | "red";
    run: () => void;
  }

  const info = $derived(wizard.info);
  const version = $derived(info?.version ?? "");
  const installed = $derived(info?.installed?.version ?? "?");

  function primaryAction(): Action {
    const run = () => wizard.maintain();
    switch (info?.change) {
      case "same":
        return {
          id: "repair",
          icon: "refresh",
          title: t("setup.maintenance.repair"),
          hint: t("setup.maintenance.repair_hint", { version }),
          hue: "blue",
          run,
        };
      case "downgrade":
        return {
          id: "downgrade",
          icon: "arrow-down",
          title: t("setup.maintenance.downgrade", { version }),
          hint: t("setup.maintenance.downgrade_hint"),
          hue: "yellow",
          run,
        };
      default:
        return {
          id: "update",
          icon: "arrow-up",
          title: t("setup.maintenance.update", { version }),
          hint: t("setup.maintenance.update_hint"),
          hue: "green",
          run,
        };
    }
  }

  const actions = $derived<Action[]>([
    primaryAction(),
    {
      id: "open",
      icon: "play",
      title: t("setup.maintenance.open"),
      hint: t("setup.maintenance.open_hint"),
      hue: "accent",
      run: () => void wizard.launchAndQuit(),
    },
    {
      id: "uninstall",
      icon: "trash",
      title: t("setup.maintenance.uninstall"),
      hint: t("setup.maintenance.uninstall_hint"),
      hue: "red",
      run: () => wizard.go("uninstall"),
    },
  ]);
</script>

<ScreenLayout
  title={t("setup.maintenance.title")}
  subtitle={t("setup.maintenance.subtitle", { installed, folder: info?.installed?.location ?? "" })}
>
  <div class="cards">
    {#each actions as action (action.id)}
      <button class="card slab" use:press onclick={action.run}>
        <span class="icon" style:background="var(--{action.hue})" style:color="var(--on-{action.hue})"><Icon name={action.icon} size={22} /></span>
        <span class="text">
          <span class="title">{action.title}</span>
          <span class="hint">{action.hint}</span>
        </span>
        <Icon name="chevron-right" size={18} />
      </button>
    {/each}
  </div>
</ScreenLayout>

<style>
  .cards {
    display: grid;
    gap: var(--s-3);
  }

  .card {
    display: flex;
    align-items: center;
    gap: var(--s-3);
    width: 100%;
    padding: var(--s-3) var(--s-4);
    border: 2px solid var(--line);
    border-radius: var(--r-lg);
    background: var(--surface);
    color: var(--ink);
    font: inherit;
    text-align: left;
    cursor: pointer;
  }

  .icon {
    display: grid;
    place-items: center;
    flex: none;
    width: 42px;
    height: 42px;
    border-radius: var(--r-md);
  }

  .text {
    display: grid;
    flex: 1;
    gap: 2px;
  }

  .title {
    font-weight: 700;
    font-size: var(--fs-lg);
  }

  .hint {
    color: var(--ink-soft);
    font-size: var(--fs-sm);
  }
</style>
