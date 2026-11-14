<script lang="ts">
  // Language: two big cards, one per language. The choice applies at once, is saved with the other
  // interface preferences and updates the tray menu through the stored `locale`.
  import { preferences } from "$lib/audio";
  import { getLocale, t, type Locale } from "$lib/i18n/index.svelte";
  import { Icon, hueStyle, press, staggerIn, type Hue } from "$lib/ui";

  interface LanguageOption {
    code: Locale;
    hue: Hue;
  }

  const CHECK_SIZE = 20;
  const LANGUAGES: LanguageOption[] = [
    { code: "en", hue: "blue" },
    { code: "es", hue: "red" },
  ];

  const current = $derived(getLocale());
</script>

<ul class="cards" role="radiogroup" aria-label={t("ui.language")}>
  {#each LANGUAGES as language, index (language.code)}
    {@const selected = current === language.code}
    <li use:staggerIn={{ index }}>
      <button
        type="button"
        role="radio"
        aria-checked={selected}
        class={["card slab", selected && "selected"]}
        style={hueStyle(language.hue)}
        onclick={() => preferences.setLanguage(language.code)}
        use:press
      >
        <span class="code display-lg">{language.code}</span>
        <span class="name display">{t(`settings.language.name.${language.code}`)}</span>
        <span class="check" aria-hidden="true"><Icon name="check" size={CHECK_SIZE} /></span>
      </button>
    </li>
  {/each}
</ul>

<style>
  .cards {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(220px, 280px));
    gap: var(--s-5);
    margin: 0;
    padding: 0 0 var(--lift-3);
    list-style: none;
  }

  .card {
    --lift: var(--lift-2);
    position: relative;
    display: grid;
    gap: var(--s-2);
    width: 100%;
    min-height: 148px;
    padding: var(--s-4) var(--s-5);
    border-radius: var(--r-xl);
    background: var(--c-soft);
    color: var(--ink);
    text-align: left;
    align-content: space-between;
  }

  .selected {
    --lift: var(--lift-3);
    background: var(--c);
    color: var(--on-c);
  }

  .code {
    font-size: var(--fs-3xl);
    line-height: 1;
  }

  .check {
    position: absolute;
    top: var(--s-3);
    right: var(--s-3);
    display: grid;
    place-items: center;
    width: 32px;
    height: 32px;
    border-radius: var(--r-pill);
    background: var(--on-c);
    color: var(--c);
    opacity: 0;
    transform: scale(0.4);
    transition:
      opacity var(--dur-2) var(--ease-out),
      transform var(--dur-3) var(--ease-spring);
  }

  .selected .check {
    opacity: 1;
    transform: none;
  }
</style>
