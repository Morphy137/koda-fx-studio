<script lang="ts">
  // Quick setup, apps: what any app that records the microphone (Discord, OBS, games, Zoom...)
  // should be set to, as numbered steps next to a hand-drawn mock of a generic voice settings
  // panel (our own drawing, no screenshots). Every number sits inside the mock, on the setting
  // its step names, in the same order as the list.
  import { t } from "$lib/i18n/index.svelte";
  import { Callout } from "$lib/ui";
  import Hero from "./Hero.svelte";
  import { firstRun } from "./first-run.svelte";

  const STEPS = ["step_1", "step_2", "step_3", "step_4"] as const;
  const cableReady = $derived(firstRun.status?.components.cable === "ready");
</script>

<div class="apps">
  <Hero icon="headphones" hue="blue" title={t("setup.apps.title")} body={t("setup.apps.body")} />
  {#if !cableReady}
    <Callout variant="warn" icon="warning">{t("setup.apps.no_cable")}</Callout>
  {/if}
  <div class="layout">
    <ol class="steps">
      {#each STEPS as step, index (step)}
        <li><span class="pin" aria-hidden="true">{index + 1}</span><span>{t(`setup.apps.${step}`)}</span></li>
      {/each}
    </ol>

    <figure class="mock" aria-label={t("setup.apps.mock_label")}>
      <div class="window" aria-hidden="true">
        <div class="side">
          <span class="bar w60"></span>
          <span class="bar w80"></span>
          <span class="bar w70 active"></span>
          <span class="bar w50"></span>
          <span class="bar w75"></span>
        </div>
        <div class="panel">
          <p class="mtitle"><span>{t("setup.apps.mock_title")}</span><span class="pin small">1</span></p>
          <p class="mlabel">{t("setup.apps.mock_input")}</p>
          <div class="switchrow"><div class="select grow"><span class="grow">{t("setup.apps.mock_cable")}</span><span class="caret">▾</span></div><span class="pin small">2</span></div>
          <div class="switchrow"><span class="grow">{t("setup.apps.mock_sensitivity")}</span><span class="switch off"></span><span class="pin small">3</span></div>
          <div class="slider"><span class="fill"></span><span class="knob"></span></div>
          <div class="switchrow"><span class="grow">{t("setup.apps.mock_noise")}</span><span class="chip">{t("setup.apps.mock_off")}</span><span class="pin small">4</span></div>
          <div class="switchrow"><span class="grow">{t("setup.apps.mock_echo")}</span><span class="switch off"></span><span class="pin-slot"></span></div>
          <div class="switchrow"><span class="grow">{t("setup.apps.mock_agc")}</span><span class="switch off"></span><span class="pin-slot"></span></div>
        </div>
      </div>
    </figure>
  </div>
</div>

<style>
  .apps {
    display: grid;
    gap: var(--s-4);
  }

  .layout {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1.2fr);
    gap: var(--s-4);
    align-items: start;
  }

  @media (max-width: 720px) {
    .layout {
      grid-template-columns: minmax(0, 1fr);
    }
  }

  .steps {
    display: grid;
    gap: var(--s-3);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .steps li {
    display: flex;
    align-items: flex-start;
    gap: var(--s-2);
  }

  .pin {
    display: inline-grid;
    flex: none;
    place-items: center;
    width: 24px;
    height: 24px;
    border-radius: var(--r-pill);
    background: var(--accent);
    color: var(--on-accent);
    font-weight: 700;
    font-size: var(--fs-sm);
    box-shadow: 0 var(--lift-1) 0 var(--accent-deep);
  }

  /* Pins on the mock sit at the end of their row, inside the drawing. */
  .pin.small,
  .pin-slot {
    width: 20px;
    height: 20px;
    font-size: var(--fs-xs);
  }

  .pin-slot {
    flex: none;
  }

  .grow {
    flex: 1;
    min-width: 0;
  }

  .mock {
    margin: 0;
  }

  /* A neutral dark settings window, drawn with plain shapes. */
  .window {
    display: grid;
    grid-template-columns: 90px 1fr;
    overflow: visible;
    border-radius: var(--r-lg);
    background: #2b2d33;
    color: #e3e5e8;
    font-size: var(--fs-xs);
    box-shadow: 0 var(--lift-3) 0 var(--shadow-color);
  }

  .side {
    display: grid;
    align-content: start;
    gap: 10px;
    padding: 14px 10px;
    border-radius: var(--r-lg) 0 0 var(--r-lg);
    background: #232428;
  }

  .bar {
    position: relative;
    display: block;
    height: 8px;
    border-radius: 4px;
    background: #44474f;
  }

  .bar.active {
    background: #7a8cff;
  }

  .w50 { width: 50%; }
  .w60 { width: 60%; }
  .w70 { width: 70%; }
  .w75 { width: 75%; }
  .w80 { width: 80%; }

  .panel {
    display: grid;
    gap: 8px;
    padding: 14px;
  }

  .mtitle {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    font-weight: 700;
    font-size: var(--fs-sm);
  }

  .mlabel {
    color: #b5bac1;
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }

  .select,
  .switchrow {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .select {
    padding: 6px 8px;
    border: 2px solid #7a8cff;
    border-radius: 6px;
    background: #1e1f22;
  }

  .switch {
    flex: none;
    width: 30px;
    height: 16px;
    border-radius: 8px;
    background: #72767d;
  }

  .switch::after {
    content: "";
    display: block;
    width: 12px;
    height: 12px;
    margin: 2px;
    border-radius: 50%;
    background: #fff;
  }

  .chip {
    padding: 1px 8px;
    border-radius: 999px;
    background: #1e1f22;
  }

  .slider {
    position: relative;
    height: 6px;
    border-radius: 3px;
    background: #44474f;
  }

  .fill {
    position: absolute;
    inset: 0 70% 0 0;
    border-radius: 3px;
    background: #3ba55d;
  }

  .knob {
    position: absolute;
    top: -4px;
    left: calc(30% - 7px);
    width: 14px;
    height: 14px;
    border-radius: 50%;
    background: #fff;
  }
</style>
