<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  import { formatLufs } from "./format";

  interface Props {
    /** Short-term loudness in LUFS; `null` while the engine is stopped. */
    shortTermLufs: number | null;
    /** Momentary loudness in LUFS; `null` while the engine is stopped. */
    momentaryLufs: number | null;
  }

  let { shortTermLufs, momentaryLufs }: Props = $props();

  function readout(value: number | null): string {
    const text = formatLufs(value);
    return text === null ? t("audio.loudness.idle") : t("audio.loudness.value", { value: text });
  }

  const shortTerm = $derived(readout(shortTermLufs));
  const momentary = $derived(readout(momentaryLufs));
</script>

<div class="loudness" role="group" aria-label={t("audio.loudness.title")}>
  <span class="title">{t("audio.loudness.title")}</span>
  <span class="main" role="status" aria-label={t("audio.loudness.short_term")}>{shortTerm}</span>
  <span class="secondary">{t("audio.loudness.short_term")}</span>
  <span class="momentary" aria-label={t("audio.loudness.momentary")}>{momentary}</span>
  <span class="secondary">{t("audio.loudness.momentary")}</span>
  <p class="hint">{t("audio.loudness.hint")}</p>
</div>

<style>
  .loudness {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 0.25rem 0.6rem;
  }

  .title {
    width: 11rem;
    font-size: 0.85rem;
  }

  .main {
    font-size: 1.1rem;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }

  .momentary {
    margin-left: 0.5rem;
    font-variant-numeric: tabular-nums;
  }

  .secondary,
  .hint {
    color: var(--muted);
    font-size: 0.8rem;
  }

  .hint {
    flex-basis: 100%;
    margin: 0;
  }
</style>
