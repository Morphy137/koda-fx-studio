<script lang="ts">
  // The Add filter panel: every voice module the backend offers, in groups, each with its icon, name
  // and a one-line description. A module already in use is marked; choosing a new one puts it into
  // the chain and selects it. The list is built from the parameter registry, so a module the backend
  // gains later appears here on its own (in "Other" until it is given a group).
  import { chain, moduleLabel, moduleVisual } from "$lib/audio";
  import { isFxModule } from "$lib/audio/params";
  import { t } from "$lib/i18n/index.svelte";
  import { Badge, Drawer, Icon, IconButton, hueStyle } from "$lib/ui";
  import { addFilterPanel } from "./add-filter.svelte";
  import { addModule } from "./module-actions";
  import { moduleInfo } from "./ModuleInfoModal.svelte";
  import { isFixedModule, isMandatoryModule, MODULE_GROUP_ORDER, moduleGroup, moduleRank } from "./modules";
  import { selection } from "./selection.svelte";
  import { isModuleShown } from "./visible-modules.svelte";

  const DRAWER_WIDTH = "460px";
  const ICON_SIZE = 24;

  interface Entry {
    id: string;
    inUse: boolean;
  }

  /** Voice modules with an on/off switch, grouped; empty groups are left out. */
  const groups = $derived(
    MODULE_GROUP_ORDER.map((group) => ({
      group,
      entries: chain.modules
        .filter((module) => module.enabled !== null && !isFxModule(module.id) && !isFixedModule(module.id))
        .filter((module) => moduleGroup(module.id) === group)
        .sort((a, b) => moduleRank(a.id) - moduleRank(b.id))
        .map((module): Entry => ({ id: module.id, inUse: isModuleShown(module.id) })),
    })).filter((entry) => entry.entries.length > 0),
  );

  function describe(moduleId: string): string {
    const key = `voice.add.desc.${moduleId}`;
    const text = t(key);
    return text === key ? t("voice.add.desc.unknown") : text;
  }

  function hasGuide(moduleId: string): boolean {
    const key = `voice.info.${moduleId}.what`;
    return t(key) !== key;
  }

  function choose(entry: Entry) {
    if (!entry.inUse) {
      addModule(entry.id);
      return;
    }
    selection.select(entry.id);
    addFilterPanel.open = false;
  }
</script>

<Drawer
  bind:open={addFilterPanel.open}
  title={t("voice.add.title")}
  closeLabel={t("common.close")}
  hue="accent"
  width={DRAWER_WIDTH}
>
  <div class="panel">
    <p class="lead">{t("voice.add.lead")}</p>
    {#each groups as { group, entries } (group)}
      <section class="group" aria-labelledby="add-group-{group}">
        <h3 id="add-group-{group}" class="eyebrow">{t(`voice.add.group.${group}`)}</h3>
        <ul class="list" role="list">
          {#each entries as entry (entry.id)}
            {@const visual = moduleVisual(entry.id)}
            <li class="row" style={hueStyle(visual.hue)}>
              <button type="button" class="entry" onclick={() => choose(entry)}>
                <span class="mark" aria-hidden="true"><Icon name={visual.icon} size={ICON_SIZE} /></span>
                <span class="text">
                  <span class="head">
                    <span class="name">{moduleLabel(entry.id)}</span>
                    {#if entry.inUse}
                      <Badge hue="ink" size="sm">
                        {isMandatoryModule(entry.id) ? t("voice.add.always_on") : t("voice.add.in_use")}
                      </Badge>
                    {/if}
                  </span>
                  <span class="desc">{describe(entry.id)}</span>
                </span>
                <span class="sr-only">
                  {entry.inUse ? t("voice.add.action_show") : t("voice.add.action_add")}
                </span>
              </button>
              {#if hasGuide(entry.id)}
                <IconButton
                  icon="info"
                  variant="ghost"
                  size="sm"
                  hue="ink"
                  label={t("voice.add.info", { module: moduleLabel(entry.id) })}
                  onclick={() => moduleInfo.show(entry.id)}
                />
              {/if}
            </li>
          {/each}
        </ul>
      </section>
    {/each}
  </div>
</Drawer>

<style>
  .panel {
    display: grid;
    gap: var(--s-4);
  }

  .lead {
    font-size: var(--fs-sm);
    line-height: 1.45;
    color: var(--ink-soft);
  }

  .group {
    display: grid;
    gap: var(--s-2);
  }

  .list {
    display: grid;
    gap: var(--s-2);
  }

  .row {
    display: flex;
    align-items: center;
    gap: var(--s-1);
    padding-right: var(--s-2);
    border-radius: var(--r-md);
    background: var(--nested-fill);
  }

  .entry {
    display: flex;
    flex: 1;
    align-items: center;
    gap: var(--s-3);
    min-width: 0;
    padding: var(--s-2) var(--s-3);
    border-radius: var(--r-md);
    color: var(--ink);
    text-align: left;
  }

  .entry:hover {
    background: color-mix(in srgb, var(--c) 14%, transparent);
  }

  .mark {
    display: grid;
    flex: none;
    place-items: center;
    width: 44px;
    height: 44px;
    border-radius: var(--r-md);
    background: var(--c);
    color: var(--on-c);
    box-shadow: 0 var(--lift-1) 0 var(--c-deep);
  }

  .text {
    display: grid;
    flex: 1;
    gap: 2px;
    min-width: 0;
  }

  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-1) var(--s-2);
  }

  .name {
    font-weight: 700;
    font-size: var(--fs-md);
  }

  .desc {
    font-size: var(--fs-sm);
    line-height: 1.35;
    color: var(--ink-soft);
  }
</style>
