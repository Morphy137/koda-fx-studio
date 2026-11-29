<script lang="ts">
  // Shown while the stores initialise: the brand mark wobbling over a spinner.
  import { t } from "$lib/i18n/index.svelte";
  import { BrandMark, Spinner } from "$lib/ui";

  const MARK_SIZE = 96;
</script>

<div class="loading" role="status" aria-live="polite">
  <span class="mark" aria-hidden="true"><BrandMark size={MARK_SIZE} /></span>
  <p class="display name">{t("app.title")}</p>
  <Spinner size={22} label={t("shell.loading")} />
</div>

<style>
  .loading {
    display: grid;
    align-content: center;
    justify-items: center;
    gap: var(--s-4);
    height: 100%;
    min-height: 320px;
  }

  .mark {
    animation: wobble calc(var(--dur-loop) * 1.5) var(--ease-in-out) infinite alternate;
  }

  .name {
    font-size: var(--fs-2xl);
    letter-spacing: 0.1em;
  }

  @keyframes wobble {
    from {
      transform: rotate(-7deg) translateY(2px);
    }
    to {
      transform: rotate(5deg) translateY(-4px);
    }
  }
</style>
