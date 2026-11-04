<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import { LOCALES, getLocale, setLocale, t, type Locale } from "$lib/i18n/index.svelte";

  interface AppInfo {
    version: string;
  }

  let version = $state("…");

  onMount(async () => {
    const info = await invoke<AppInfo>("app_info");
    version = info.version;
  });

  function onLocaleChange(event: Event) {
    setLocale((event.currentTarget as HTMLSelectElement).value as Locale);
  }
</script>

<main class="shell">
  <header>
    <h1>{t("app.title")}</h1>
    <p class="subtitle">{t("app.subtitle")}</p>
  </header>

  <p class="status">{t("app.status.scaffold")}</p>

  <footer>
    <span>{t("app.version", { version })}</span>
    <label>
      {t("ui.language")}
      <select value={getLocale()} onchange={onLocaleChange}>
        {#each Object.keys(LOCALES) as locale}
          <option value={locale}>{locale.toUpperCase()}</option>
        {/each}
      </select>
    </label>
  </footer>
</main>

<style>
  :global(:root) {
    --bg: #0e0f13;
    --surface: #171920;
    --text: #eef0f5;
    --muted: #8a90a2;
    --accent: #3ddc84;
    font-family: "Segoe UI Variable", "Segoe UI", Inter, sans-serif;
    color: var(--text);
    background: var(--bg);
  }

  :global(body) {
    margin: 0;
  }

  .shell {
    min-height: 100vh;
    display: flex;
    flex-direction: column;
    justify-content: center;
    align-items: center;
    gap: 1.5rem;
    background: radial-gradient(circle at 50% 0%, #1d2a22 0%, var(--bg) 60%);
  }

  h1 {
    margin: 0;
    font-size: 2.5rem;
    letter-spacing: -0.02em;
  }

  .subtitle,
  footer {
    color: var(--muted);
  }

  .subtitle {
    margin: 0.25rem 0 0;
    text-align: center;
  }

  .status {
    padding: 0.75rem 1.25rem;
    border-radius: 12px;
    background: var(--surface);
    border: 1px solid color-mix(in srgb, var(--accent) 30%, transparent);
  }

  footer {
    display: flex;
    gap: 1.5rem;
    align-items: center;
    font-size: 0.875rem;
  }

  select {
    margin-left: 0.5rem;
    background: var(--surface);
    color: var(--text);
    border: 1px solid #2a2d38;
    border-radius: 6px;
    padding: 0.2rem 0.4rem;
  }
</style>
