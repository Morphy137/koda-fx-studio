<script lang="ts">
  // The side menu: seven destinations (Settings pinned at the bottom), collapsible between an
  // icon rail and icon + label. A custom context menu offers collapse/expand and Settings.
  import { goto } from "$app/navigation";
  import { page } from "$app/state";
  import { preferences } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { ContextMenu, IconButton, SidebarItem, type MenuItem } from "$lib/ui";
  import { NAV_ITEMS, SETTINGS_PATH, isActivePath } from "./nav";

  const SHORTCUT = "Ctrl+B";
  const mainItems = NAV_ITEMS.filter((item) => item.path !== SETTINGS_PATH);
  const settingsItem = NAV_ITEMS.find((item) => item.path === SETTINGS_PATH);

  const collapsed = $derived(preferences.sidebarCollapsed);
  const toggleLabel = $derived(collapsed ? t("shell.sidebar.expand") : t("shell.sidebar.collapse"));

  const menuItems = $derived<MenuItem[]>([
    {
      id: "toggle",
      label: toggleLabel,
      icon: collapsed ? "chevron-right" : "chevron-left",
      shortcut: SHORTCUT,
      onselect: () => preferences.setSidebarCollapsed(!collapsed),
    },
    { id: "settings", label: t("nav.settings"), icon: "gear", onselect: () => void goto(SETTINGS_PATH) },
  ]);
</script>

<ContextMenu items={menuItems} label={t("shell.sidebar.menu")}>
  <aside class={["sidebar", collapsed && "collapsed"]}>
    <nav class="nav" aria-label={t("shell.sidebar.label")}>
      <ul class="list" role="list">
        {#each mainItems as item (item.id)}
          <li>
            <SidebarItem
              href={item.path}
              icon={item.icon}
              hue={item.hue}
              label={t(item.labelKey)}
              active={isActivePath(item, page.url.pathname)}
              shortcut={`Ctrl+${item.shortcut}`}
              {collapsed}
            />
          </li>
        {/each}
      </ul>
      <ul class="list pinned" role="list">
        {#if settingsItem}
          <li>
            <SidebarItem
              href={settingsItem.path}
              icon={settingsItem.icon}
              hue={settingsItem.hue}
              label={t(settingsItem.labelKey)}
              active={isActivePath(settingsItem, page.url.pathname)}
              shortcut={`Ctrl+${settingsItem.shortcut}`}
              {collapsed}
            />
          </li>
        {/if}
        <li class="toggle">
          <IconButton
            icon={collapsed ? "chevron-right" : "chevron-left"}
            label={toggleLabel}
            shortcut={SHORTCUT}
            variant="ghost"
            hue="neutral"
            tooltip="right"
            aria-expanded={!collapsed}
            onclick={() => preferences.setSidebarCollapsed(!collapsed)}
          />
        </li>
      </ul>
    </nav>
  </aside>
</ContextMenu>

<style>
  .sidebar {
    grid-area: sidebar;
    display: flex;
    flex-direction: column;
    width: var(--sidebar-width-open);
    min-height: 0;
    padding: var(--s-3) var(--s-3) var(--s-3) var(--s-2);
    transition: width var(--dur-3) var(--ease-out);
  }

  .collapsed {
    width: var(--sidebar-width);
  }

  .nav {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: var(--s-4);
    min-height: 0;
  }

  .list {
    display: grid;
    gap: var(--s-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  /* Entries shrink with the rail instead of being held open by their hidden labels. */
  .list > li {
    min-width: 0;
  }

  .pinned {
    margin-top: auto;
  }

  .toggle {
    display: flex;
    justify-content: center;
  }
</style>
