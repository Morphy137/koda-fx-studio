<script lang="ts">
  // Echo cancellation: how hard the leftover echo is suppressed, what the canceller is doing right
  // now (cancelling what the PC plays, nothing playing, or no access to what the PC plays) and,
  // once it has an estimate, how much echo it removes and how late the echo arrives.
  import { chain, engine, moduleVisual, optionLabel } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Badge, SegmentedControl, type Hue, type IconName } from "$lib/ui";
  import Display from "../displays/Display.svelte";
  import { ECHO_CANCEL } from "./param-ids";

  type EchoState = "cancelling" | "idle" | "no_reference" | "unsupported";

  const MODULE = "echo_cancel";
  const uiHue = moduleVisual(MODULE).hue;
  const DEFAULT_STRENGTH = "normal";
  const DECIMALS = 0;

  const STATE_BADGE: Record<EchoState, { hue: Hue; icon: IconName }> = {
    cancelling: { hue: "ok", icon: "check" },
    idle: { hue: "neutral", icon: "volume-off" },
    no_reference: { hue: "warn", icon: "warning" },
    unsupported: { hue: "warn", icon: "warning" },
  };

  const strengthDescriptor = $derived(chain.descriptor(ECHO_CANCEL.strength));
  const strengthOptions = $derived(
    (strengthDescriptor?.options ?? []).map((value) => ({
      value,
      label: strengthDescriptor ? optionLabel(strengthDescriptor, value) : value,
    })),
  );
  const strength = $derived(
    String(chain.values[ECHO_CANCEL.strength] ?? strengthDescriptor?.default ?? DEFAULT_STRENGTH),
  );

  const enabled = $derived(chain.moduleEnabled(MODULE) !== false);
  const meter = $derived(engine.meters?.echo_cancel ?? null);
  /** Only meaningful while the engine runs and the module is on. */
  const state = $derived<EchoState | null>(engine.running && enabled && meter ? meter.state : null);
  const showFigures = $derived(state === "cancelling" || state === "idle");
</script>

<div class="echo">
  {#if strengthDescriptor}
    <div class="strength">
      <SegmentedControl
        hue={uiHue}
        options={strengthOptions}
        value={strength}
        aria-label={t("audio.param.echo_cancel.strength")}
        onchange={(value) => chain.setParam(strengthDescriptor, value)}
      />
      <p class="hint">{t(`audio.echo_cancel_strength_hint.${strength}`)}</p>
    </div>
  {/if}
  <Display caption={t("voice.echo.status")} class="status">
    <div class="state" role="status">
      {#if state}
        <Badge hue={STATE_BADGE[state].hue} icon={STATE_BADGE[state].icon} size="sm">
          {t(`voice.echo.state.${state}`)}
        </Badge>
        <p class="detail">{t(`voice.echo.state_hint.${state}`)}</p>
      {:else}
        <p class="detail">{t(enabled ? "voice.echo.stopped" : "voice.echo.off")}</p>
      {/if}
    </div>
    {#if showFigures && meter}
      <dl class="figures mono">
        <div>
          <dt>{t("voice.echo.removed")}</dt>
          <dd>{meter.erle_db === null ? "–" : t("audio.unit.db", { value: meter.erle_db.toFixed(DECIMALS) })}</dd>
        </div>
        <div>
          <dt>{t("voice.echo.delay")}</dt>
          <dd>{meter.delay_ms === null ? "–" : t("audio.unit.ms", { value: meter.delay_ms.toFixed(DECIMALS) })}</dd>
        </div>
      </dl>
    {/if}
  </Display>
  <p class="tip">{t("voice.echo.headphones_tip")}</p>
</div>

<style>
  .echo {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-start;
    justify-content: space-between;
    gap: var(--s-5) var(--s-6);
  }

  .strength {
    display: grid;
    flex: 1 1 260px;
    justify-items: start;
    gap: var(--s-2);
  }

  .hint,
  .tip,
  .detail {
    margin: 0;
    color: var(--ink-soft);
    font-size: var(--fs-sm);
  }

  .detail {
    color: var(--on-sunken-soft);
  }

  .tip {
    flex-basis: 100%;
  }

  .echo :global(.status) {
    flex: 1 1 260px;
    min-width: 220px;
  }

  .state {
    display: grid;
    justify-items: start;
    gap: var(--s-2);
  }

  .figures {
    display: flex;
    gap: var(--s-5);
    margin: 0;
  }

  .figures dt {
    font-family: var(--font-display);
    font-stretch: var(--display-stretch);
    font-size: var(--fs-xs);
    letter-spacing: var(--display-tracking);
    text-transform: uppercase;
    color: var(--on-sunken-soft);
  }

  .figures dd {
    margin: 0;
    color: var(--on-sunken);
    font-size: var(--fs-lg);
    font-variant-numeric: tabular-nums;
  }
</style>
