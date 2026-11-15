<script lang="ts">
  // The equaliser editor: the interactive graph across the full width, the eight band pills, and
  // the controls of the selected band. The graph draws the backend's true response (refreshed on
  // `eqRevision`, coalesced) and falls back to its own approximation while that is stale.
  import { onDestroy } from "svelte";
  import { chain, moduleVisual } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Button, Menu, confirmDialog, type MenuItem, type Point } from "$lib/ui";
  import type { EqBand, EqBandPatch } from "$lib/ui/audio";
  import { controlHue } from "../modules";
  import BandChips from "./BandChips.svelte";
  import BandRow from "./BandRow.svelte";
  import { bandMenuItems } from "./band-menu";
  import { bandNumberOf, bandParamId, EQ_MODULE, readBand } from "./eq-bands";
  import { EqResponse } from "./eq-response.svelte";
  import EqPlot from "./EqPlot.svelte";

  const hue = controlHue(moduleVisual(EQ_MODULE).hue);
  const FLAT_GAIN_DB = 0;
  const PATCH_PARAMS: Record<keyof EqBandPatch, string> = {
    frequencyHz: "frequency_hz",
    gainDb: "gain_db",
    q: "q",
  };

  const response = new EqResponse();
  onDestroy(() => response.dispose());

  const numbers = $derived(
    [
      ...new Set(
        (chain.modules.find((module) => module.id === EQ_MODULE)?.params ?? []).flatMap((descriptor) => {
          const match = /^band(\d+)$/.exec(descriptor.group ?? "");
          return match ? [Number(match[1])] : [];
        }),
      ),
    ].sort((a, b) => a - b),
  );
  const moduleOn = $derived(chain.moduleEnabled(EQ_MODULE) !== false);
  const current = $derived(numbers.map((number) => readBand(number)));

  /** The bands as the user is shaping them: held during a gesture so outside updates cannot fight it. */
  let gesture = $state.raw<EqBand[] | null>(null);
  const bands = $derived((gesture ?? current).map((band) => ({ ...band, enabled: band.enabled && moduleOn })));

  let selectedBand = $state(1);
  let selectedId = $state<string | null>("band1");
  let menuPoint = $state<Point | null>(null);
  let menuNumber = $state<number | null>(null);
  let menuOpen = $state(false);

  $effect(() => {
    void chain.eqRevision;
    response.request();
  });

  // Clicking a node selects it; the band row follows (a click on the background keeps the row).
  $effect(() => {
    if (selectedId !== null) selectedBand = bandNumberOf(selectedId);
  });

  function applyPatch(event: { id: string; patch: EqBandPatch }) {
    const number = bandNumberOf(event.id);
    gesture = (gesture ?? current).map((band) => (band.id === event.id ? { ...band, ...event.patch } : band));
    for (const [field, value] of Object.entries(event.patch) as [keyof EqBandPatch, number][]) {
      chain.setParamById(bandParamId(number, PATCH_PARAMS[field]), value);
    }
  }

  function selectNumber(number: number) {
    selectedBand = number;
    selectedId = `band${number}`;
  }

  function openMenu(event: { id: string; x: number; y: number }) {
    menuNumber = bandNumberOf(event.id);
    menuPoint = { x: event.x, y: event.y };
    menuOpen = true;
  }

  const menuItems = $derived<MenuItem[]>(menuNumber === null ? [] : bandMenuItems(menuNumber));

  async function flatten() {
    const confirmed = await confirmDialog({
      title: t("voice.eq.flatten_title"),
      message: t("voice.eq.flatten_message"),
      confirmLabel: t("voice.eq.flatten"),
      cancelLabel: t("common.cancel"),
    });
    if (!confirmed) return;
    for (const number of numbers) chain.setParamById(bandParamId(number, "gain_db"), FLAT_GAIN_DB);
  }
</script>

<div class="eq">
  <EqPlot
    {bands}
    curve={moduleOn ? response.curve : null}
    bind:selectedId
    {hue}
    onbandchange={applyPatch}
    onbandcommit={() => (gesture = null)}
    onbandcontext={openMenu}
  />
  <div class="bar">
    <BandChips {numbers} selected={selectedBand} onselect={selectNumber} />
    <Button variant="soft" size="sm" icon="minus" onclick={flatten}>{t("voice.eq.flatten")}</Button>
  </div>
  <BandRow number={selectedBand} />
</div>

<Menu bind:open={menuOpen} anchor={menuPoint} items={menuItems} label={t("audio.eq.band_heading")} />

<style>
  .eq {
    display: grid;
    gap: var(--s-3);
    min-width: 0;
  }

  .bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--s-3);
  }
</style>
