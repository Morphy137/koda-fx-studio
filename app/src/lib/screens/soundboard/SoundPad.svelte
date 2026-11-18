<script lang="ts">
  // One sound as a compact card: its icon, name, length, "long" mark and shortcut hint, with a
  // progress bar while it plays and a favourite star. A loading pad shows a spinner; an unavailable
  // one is muted, says why and reloads the file when pressed. The overflow button opens the same
  // menu as a right click, and Alt+Left / Alt+Right move the pad one place.
  import { tick } from "svelte";
  import { errorLabel, preferences, soundboard, type SoundInfo } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { CardTile, Icon, Spinner } from "$lib/ui";
  import { soundLook } from "../cards/card-appearance";
  import { moveSound } from "./sound-order";
  import { padLabel, pressPad } from "./sound-actions";
  import { formatDuration, isPressable, modeLabel, playedLengthMs } from "./sound-visuals";

  interface Props {
    sound: SoundInfo;
  }

  const SPINNER_SIZE = 22;
  const TAG_ICON_SIZE = 12;

  let { sound }: Props = $props();

  let button: HTMLButtonElement | undefined = $state();

  const look = $derived(soundLook(sound));
  const info = $derived(soundboard.playback.get(sound.id));
  const preparing = $derived(sound.state === "preparing");
  const playing = $derived(info !== undefined);
  const fraction = $derived(info && info.length_ms > 0 ? Math.min(1, info.position_ms / info.length_ms) : 0);
  const length = $derived(playedLengthMs(sound));
  const favorite = $derived(preferences.isFavoriteSound(sound.id));
  const unavailableReason = $derived(
    errorLabel({ code: sound.error ?? "audio.sound_load_failed", message: "" }),
  );
  const shortcutLabel = $derived(
    sound.shortcut ? t("soundboard.shortcut.keys", { shortcut: sound.shortcut }) : undefined,
  );
  const hint = $derived(
    [
      modeLabel(sound.mode),
      length !== null ? formatDuration(length) : null,
      sound.long ? t("soundboard.pad.long_label") : null,
      sound.shortcut,
    ]
      .filter(Boolean)
      .join(" · "),
  );

  /** Alt+Left / Alt+Right move the pad one place; focus follows it to its new spot. */
  async function onkeydown(event: KeyboardEvent) {
    if (!event.altKey || (event.key !== "ArrowLeft" && event.key !== "ArrowRight")) return;
    event.preventDefault();
    await moveSound(sound.id, event.key === "ArrowLeft" ? -1 : 1);
    await tick();
    button?.focus({ preventScroll: false });
  }
</script>

{#snippet shortcutKey()}
  {#if sound.shortcut}
    <span class="key" aria-label={shortcutLabel}>{sound.shortcut}</span>
  {/if}
{/snippet}

{#snippet normalMeta()}
  {#if preparing}
    <span role="status">{t("soundboard.pad.preparing")}</span>
  {:else if playing}
    <span class="bars" aria-hidden="true"><i></i><i></i><i></i></span>
    <span>{t("soundboard.pad.playing")}</span>
  {:else if length !== null}
    <span>{formatDuration(length)}</span>
  {/if}
  {#if sound.long}
    <span class="tag" role="img" aria-label={t("soundboard.pad.long_label")}>
      <Icon name="clock" size={TAG_ICON_SIZE} />
    </span>
  {/if}
  {@render shortcutKey()}
{/snippet}

{#snippet spinner()}
  <Spinner size={SPINNER_SIZE} />
{/snippet}

{#snippet loadingMeta()}
  <span>{t("soundboard.pad.loading")}</span>
{/snippet}

{#snippet unavailableMeta()}
  <span role="status">{unavailableReason}</span>
{/snippet}

{#if isPressable(sound)}
  <CardTile
    bind:ref={button}
    name={look.name}
    icon={look.icon}
    hue={look.hue}
    {hint}
    {playing}
    glyph={preparing ? spinner : undefined}
    meta={normalMeta}
    progress={playing ? fraction : null}
    progressLabel={t("soundboard.pad.progress", { name: look.name })}
    {favorite}
    favoriteLabel={t(favorite ? "cards.favorite_remove" : "cards.favorite_add", { name: look.name })}
    onToggleFavorite={() => preferences.toggleFavoriteSound(sound.id)}
    menuLabel={t("cards.more", { name: look.name })}
    aria-label={padLabel(sound)}
    aria-busy={preparing}
    onclick={() => pressPad(sound)}
    {onkeydown}
  />
{:else if sound.state === "loading"}
  <CardTile
    name={look.name}
    hue="neutral"
    status="loading"
    glyph={spinner}
    meta={loadingMeta}
    menuLabel={t("cards.more", { name: look.name })}
  />
{:else}
  <CardTile
    name={look.name}
    icon="warning"
    hue="neutral"
    status="unavailable"
    hint={unavailableReason}
    meta={unavailableMeta}
    menuLabel={t("cards.more", { name: look.name })}
    aria-label={t("soundboard.pad.reload_label", { name: look.name })}
    onclick={() => void soundboard.reload(sound.id)}
  />
{/if}

<style>
  .key {
    flex: 0 1 auto;
    min-width: 0;
    max-width: 100%;
    padding: 0 var(--s-1);
    border-radius: var(--r-xs);
    background: color-mix(in srgb, var(--on-c) 16%, transparent);
    font-size: var(--fs-xs);
    line-height: var(--s-4);
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .tag {
    display: inline-grid;
    flex: none;
    place-items: center;
    width: var(--s-4);
    height: var(--s-4);
    border-radius: var(--r-pill);
    background: color-mix(in srgb, var(--on-c) 16%, transparent);
  }

  .bars {
    display: inline-flex;
    flex: none;
    align-items: flex-end;
    gap: 2px;
    height: 12px;
  }

  .bars i {
    width: 3px;
    height: 100%;
    border-radius: 1px;
    background: currentColor;
    transform-origin: bottom;
    animation: bar var(--dur-loop) var(--ease-in-out) infinite alternate;
  }

  .bars i:nth-child(2) {
    animation-delay: calc(var(--dur-loop) * -0.33);
  }

  .bars i:nth-child(3) {
    animation-delay: calc(var(--dur-loop) * -0.66);
  }

  @keyframes bar {
    from {
      transform: scaleY(0.25);
    }
    to {
      transform: scaleY(1);
    }
  }
</style>
