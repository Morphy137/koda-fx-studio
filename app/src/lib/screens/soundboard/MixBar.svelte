<script lang="ts">
  // The soundboard mix as a compact panel of three blocks (same layout as the Effects control
  // bar): how loud sounds are for the audience, how loud they are in the headphones, and whether
  // the voice is lowered while a sound plays. Each block pairs a slider with its value.
  import type { Snippet } from "svelte";
  import { soundboard, MAX_DUCK_DEPTH_DB, MAX_SOUND_VOLUME } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Icon, Panel, Slider, Toggle, hueStyle, type Hue, type IconName } from "$lib/ui";
  import FieldLabel from "./FieldLabel.svelte";

  const ICON_SIZE = 24;
  const UNITY_VOLUME = 1;
  const DEFAULT_DUCK_DEPTH_DB = 12;
  const VOLUME_STEP = 0.01;
  const PERCENT = 100;

  const ids = $props.id();

  const mix = $derived(soundboard.mix);

  const percent = (volume: number) => t("soundboard.mix.volume_value", { percent: Math.round(volume * PERCENT) });
  const decibels = (value: number) => t("soundboard.mix.depth_value", { value: Math.round(value) });
</script>

<Panel padding="md" aria-label={t("soundboard.mix.title")}>
  <div class="bar">
    {#snippet block(icon: IconName, hue: Hue, active: boolean, body: Snippet)}
      <div class="block">
        <span class="icon-box" style={hueStyle(active ? hue : "neutral")} aria-hidden="true">
          <Icon name={icon} size={ICON_SIZE} />
        </span>
        <div class="body">{@render body()}</div>
      </div>
    {/snippet}

    {#snippet cable()}
        <div class="head">
          <FieldLabel id="{ids}-cable" label={t("soundboard.mix.cable")} info={t("soundboard.mix.cable_info")} />
        </div>
        <div class="control">
          <Slider
            value={mix.cable_volume}
            min={0}
            max={MAX_SOUND_VOLUME}
            step={VOLUME_STEP}
            defaultValue={UNITY_VOLUME}
            hue="accent"
            bubble="never"
            format={percent}
            aria-labelledby="{ids}-cable"
            oninput={(value) => soundboard.setMix({ cable_volume: value })}
          />
          <span class="value">{percent(mix.cable_volume)}</span>
        </div>
    {/snippet}

    {#snippet monitor()}
        <div class="head">
          <FieldLabel
            id="{ids}-monitor"
            label={t("soundboard.mix.monitor")}
            info={t("soundboard.mix.monitor_info")}
          />
          <Toggle
            hue="blue"
            size="sm"
            checked={mix.monitor_enabled}
            aria-label={t("soundboard.mix.monitor_toggle")}
            onchange={(enabled) => soundboard.setMix({ monitor_enabled: enabled })}
          />
        </div>
        <div class="control">
          <Slider
            value={mix.monitor_volume}
            min={0}
            max={MAX_SOUND_VOLUME}
            step={VOLUME_STEP}
            defaultValue={UNITY_VOLUME}
            hue="blue"
            bubble="never"
            disabled={!mix.monitor_enabled}
            format={percent}
            aria-labelledby="{ids}-monitor"
            oninput={(value) => soundboard.setMix({ monitor_volume: value })}
          />
          <span class="value">{percent(mix.monitor_volume)}</span>
        </div>
    {/snippet}

    {#snippet duck()}
        <div class="head">
          <FieldLabel id="{ids}-duck" label={t("soundboard.mix.duck")} info={t("soundboard.mix.duck_info")} />
          <Toggle
            hue="purple"
            size="sm"
            checked={mix.duck_enabled}
            aria-label={t("soundboard.mix.duck")}
            onchange={(enabled) => soundboard.setMix({ duck_enabled: enabled })}
          />
        </div>
        <div class="control">
          <Slider
            value={mix.duck_depth_db}
            min={0}
            max={MAX_DUCK_DEPTH_DB}
            step={1}
            defaultValue={DEFAULT_DUCK_DEPTH_DB}
            hue="purple"
            bubble="never"
            disabled={!mix.duck_enabled}
            format={decibels}
            aria-label={t("soundboard.mix.duck_depth")}
            oninput={(value) => soundboard.setMix({ duck_depth_db: value })}
          />
          <span class="value">{decibels(mix.duck_depth_db)}</span>
        </div>
    {/snippet}

    {@render block("volume", "accent", true, cable)}
    {@render block("headphones", "blue", mix.monitor_enabled, monitor)}
    {@render block("waveform", "purple", mix.duck_enabled, duck)}
  </div>
</Panel>

<style>
  .bar {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(280px, 1fr));
    gap: var(--s-4);
    align-items: stretch;
  }

  .block {
    display: flex;
    align-items: center;
    gap: var(--s-3);
    min-width: 0;
    min-height: 68px;
    padding: var(--s-3) var(--s-4);
    border-radius: var(--r-lg);
    background: var(--surface-2);
  }

  .icon-box {
    display: grid;
    flex: none;
    place-items: center;
    width: 44px;
    height: 44px;
    border-radius: var(--r-md);
    background: var(--c);
    color: var(--on-c);
    box-shadow: 0 var(--lift-2) 0 var(--c-deep);
    transition:
      background-color var(--dur-2) var(--ease-out),
      color var(--dur-2) var(--ease-out);
  }

  .body {
    display: grid;
    flex: 1;
    gap: var(--s-1);
    min-width: 0;
  }

  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--s-2);
  }

  .control {
    display: flex;
    align-items: center;
    gap: var(--s-3);
  }

  .control :global(.slider) {
    flex: 1;
    min-width: 0;
  }

  .value {
    flex: none;
    min-width: 5ch;
    font-family: var(--font-mono);
    font-size: var(--fs-sm);
    font-variant-numeric: tabular-nums;
    text-align: right;
  }
</style>
