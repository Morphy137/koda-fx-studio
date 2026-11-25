<script lang="ts">
  // The guided VB-Cable install: why it's needed, VB-Audio's official page in the browser, the
  // pack spotted in Downloads (or picked by hand), and VB-Audio's own installer run elevated.
  // The app never downloads or ships the driver itself.
  import { t } from "$lib/i18n/index.svelte";
  import { Button, Callout, Icon, Spinner, confirmDialog, hueStyle, type Hue, type IconName } from "$lib/ui";
  import Hero from "./Hero.svelte";
  import { fileName } from "./flow.js";
  import { firstRun } from "./first-run.svelte";

  /** The three short facts under the intro, each with its own hue. */
  const FACTS: readonly { key: string; icon: IconName; hue: Hue }[] = [
    { key: "setup.cable.why_apps", icon: "headphones", hue: "blue" },
    { key: "setup.cable.why_safe", icon: "lock", hue: "green" },
    { key: "setup.cable.why_admin", icon: "refresh", hue: "orange" },
  ];

  const install = $derived(firstRun.install);
  const notice = $derived.by(() => {
    const code = install.notice;
    if (!code) return null;
    const key = `setup.cable.notice.${code.replace(/^setup\./, "")}`;
    const text = t(key);
    return text === key ? t("setup.cable.notice.generic") : text;
  });

  async function skip() {
    const confirmed = await confirmDialog({
      title: t("setup.cable.skip_title"),
      message: t("setup.cable.skip_body"),
      confirmLabel: t("setup.cable.skip_confirm"),
      cancelLabel: t("setup.cancel"),
    });
    if (confirmed) await firstRun.skipCable();
  }
</script>

<div class="cable">
  {#if install.phase === "intro"}
    <Hero icon="usb" hue="blue" title={t("setup.cable.intro_title")} body={t("setup.cable.intro_body")}>
      <Button icon="globe" onclick={() => void firstRun.openDownloadPage()}>{t("setup.cable.open_page")}</Button>
      <Button variant="soft" hue="neutral" icon="search" onclick={() => void firstRun.lookForPack()}>{t("setup.cable.have_it")}</Button>
    </Hero>
    <ul class="why">
      {#each FACTS as fact (fact.key)}
        <li style={hueStyle(fact.hue)}>
          <span class="fact-icon" aria-hidden="true"><Icon name={fact.icon} size={16} /></span>{t(fact.key)}
        </li>
      {/each}
    </ul>
    <div class="skip">
      <Button variant="ghost" hue="neutral" size="sm" onclick={() => void skip()}>{t("setup.cable.skip")}</Button>
    </div>
  {:else if install.phase === "waiting"}
    <Hero icon="import" hue="blue" title={t("setup.cable.waiting_title")} pulse>
      <span class="status"><Spinner size={16} />{t("setup.cable.waiting_status")}</span>
    </Hero>
    <ol class="steps">
      <li>{t("setup.cable.waiting_step_1")}</li>
      <li>{t("setup.cable.waiting_step_2")}</li>
    </ol>
    <div class="row">
      <Button variant="soft" hue="neutral" icon="pencil" onclick={() => void firstRun.pickPack(false)}>{t("setup.cable.pick_file")}</Button>
      <Button variant="soft" hue="neutral" icon="folder-open" onclick={() => void firstRun.pickPack(true)}>{t("setup.cable.pick_folder")}</Button>
      <Button variant="ghost" hue="neutral" icon="globe" onclick={() => void firstRun.openDownloadPage()}>{t("setup.cable.open_again")}</Button>
      <Button variant="ghost" hue="neutral" onclick={() => firstRun.backToIntro()}>{t("setup.back")}</Button>
    </div>
  {:else if install.phase === "found" && install.pack}
    <Hero icon="check" hue="green" title={t("setup.cable.found_title")} body={t("setup.cable.found_body")}>
      <Button icon="lock" onclick={() => void firstRun.runInstaller()}>{t("setup.cable.install")}</Button>
      <Button variant="soft" hue="neutral" onclick={() => void firstRun.pickPack(false)}>{t("setup.cable.choose_other")}</Button>
    </Hero>
    <p class="file mono"><Icon name="save" size={16} />{fileName(install.pack.path)}</p>
  {:else if install.phase === "installing"}
    <Hero icon="lock" hue="blue" title={t("setup.cable.installing_title")} body={t("setup.cable.installing_body")} pulse>
      <Spinner size={22} label={t("setup.cable.installing_title")} />
    </Hero>
  {:else if install.phase === "installed"}
    <Hero icon="check" hue="ok" title={t("setup.cable.installed_title")} body={t("setup.cable.installed_body")} />
  {:else}
    <div class="center"><Spinner size={28} /></div>
  {/if}

  {#if notice}
    <Callout variant="warn" icon="warning">{notice}</Callout>
  {/if}
  {#if install.phase === "waiting" || install.phase === "found"}
    <div class="skip">
      <Button variant="ghost" hue="neutral" size="sm" onclick={() => void skip()}>{t("setup.cable.skip")}</Button>
    </div>
  {/if}
</div>

<style>
  .cable {
    display: grid;
    gap: var(--s-4);
  }

  .why {
    display: flex;
    flex-wrap: wrap;
    gap: var(--s-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .why li {
    display: inline-flex;
    align-items: center;
    gap: var(--s-2);
    padding: var(--s-1) var(--s-3) var(--s-1) var(--s-1);
    border-radius: var(--r-pill);
    background: var(--c-soft);
    color: var(--ink);
    font-size: var(--fs-sm);
    font-weight: 600;
    box-shadow: 0 var(--lift-1) 0 var(--c-deep);
  }

  .fact-icon {
    display: grid;
    place-items: center;
    width: 28px;
    height: 28px;
    border-radius: var(--r-pill);
    background: var(--c);
    color: var(--on-c);
  }

  .steps {
    display: grid;
    gap: var(--s-2);
    margin: 0;
    padding-left: var(--s-5);
  }

  .status {
    display: inline-flex;
    align-items: center;
    gap: var(--s-2);
    color: var(--ink-soft);
  }

  .row {
    display: flex;
    flex-wrap: wrap;
    gap: var(--s-2);
  }

  .file {
    display: inline-flex;
    align-items: center;
    gap: var(--s-2);
    justify-self: start;
    padding: var(--s-2) var(--s-3);
    border-radius: var(--r-md);
    background: var(--surface);
    word-break: break-all;
  }

  .skip {
    display: flex;
    justify-content: flex-end;
  }

  .center {
    display: grid;
    place-items: center;
    padding: var(--s-6) 0;
  }
</style>
