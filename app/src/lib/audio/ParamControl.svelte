<script lang="ts">
  import { formatParamValue, optionLabel, paramLabel } from "./labels";
  import {
    SLIDER_STEPS,
    displayRange,
    formatNumber,
    fromDisplay,
    isBool,
    isChoice,
    isFloat,
    numberStep,
    numericValue,
    positionToValue,
    toDisplay,
    valueToPosition,
    type ParamDescriptor,
    type ParamValue,
  } from "./params";

  interface Props {
    descriptor: ParamDescriptor;
    value: ParamValue | undefined;
    onchange: (value: ParamValue) => void;
    /** Compact controls (for tables): no visible label, floats are numeric inputs. */
    compact?: boolean;
    disabled?: boolean;
  }

  let { descriptor, value, onchange, compact = false, disabled = false }: Props = $props();

  const inputId = $derived(`param-${descriptor.id}`);
  const label = $derived(paramLabel(descriptor));
  const numberValue = $derived(numericValue(value, numericValue(descriptor.default, descriptor.min)));
  const choiceValue = $derived(typeof value === "string" ? value : String(descriptor.default));
  const range = $derived(displayRange(descriptor));

  function onSlider(event: Event) {
    const position = Number((event.currentTarget as HTMLInputElement).value);
    onchange(positionToValue(descriptor, position));
  }

  function onNumber(event: Event) {
    const typed = (event.currentTarget as HTMLInputElement).valueAsNumber;
    if (Number.isNaN(typed)) return;
    onchange(fromDisplay(descriptor, typed));
  }
</script>

{#if isFloat(descriptor)}
  {#if compact}
    <input
      id={inputId}
      class="number"
      type="number"
      aria-label={label}
      min={range.min}
      max={range.max}
      step={numberStep(descriptor)}
      value={formatNumber(descriptor, numberValue)}
      {disabled}
      onchange={onNumber}
    />
  {:else}
    <div class="control">
      <label for={inputId}>{label}</label>
      <input
        id={inputId}
        type="range"
        min="0"
        max={SLIDER_STEPS}
        step="1"
        value={valueToPosition(descriptor, numberValue)}
        aria-valuetext={formatParamValue(descriptor, numberValue)}
        {disabled}
        oninput={onSlider}
      />
      <output for={inputId}>{formatParamValue(descriptor, numberValue)}</output>
    </div>
  {/if}
{:else if isBool(descriptor)}
  {#if compact}
    <input
      id={inputId}
      type="checkbox"
      aria-label={label}
      checked={value === true}
      {disabled}
      onchange={(event) => onchange(event.currentTarget.checked)}
    />
  {:else}
    <div class="control toggle">
      <input
        id={inputId}
        type="checkbox"
        checked={value === true}
        {disabled}
        onchange={(event) => onchange(event.currentTarget.checked)}
      />
      <label for={inputId}>{label}</label>
    </div>
  {/if}
{:else if isChoice(descriptor)}
  {#if compact}
    <select
      id={inputId}
      aria-label={label}
      value={choiceValue}
      {disabled}
      onchange={(event) => onchange(event.currentTarget.value)}
    >
      {#each descriptor.options as option (option)}
        <option value={option}>{optionLabel(descriptor, option)}</option>
      {/each}
    </select>
  {:else}
    <div class="control">
      <label for={inputId}>{label}</label>
      <select
        id={inputId}
        value={choiceValue}
        {disabled}
        onchange={(event) => onchange(event.currentTarget.value)}
      >
        {#each descriptor.options as option (option)}
          <option value={option}>{optionLabel(descriptor, option)}</option>
        {/each}
      </select>
    </div>
  {/if}
{:else}
  <div class="control">
    <span>{label}</span>
    <span class="unknown">{String(value ?? "")}</span>
  </div>
{/if}

<style>
  .control {
    display: grid;
    grid-template-columns: 11rem 1fr 6rem;
    align-items: center;
    gap: 0.75rem;
  }

  .control.toggle {
    grid-template-columns: auto 1fr;
    justify-content: start;
  }

  .control :global(select) {
    grid-column: 2 / 4;
    justify-self: start;
  }

  output,
  .unknown {
    color: var(--muted);
    font-size: 0.85rem;
    font-variant-numeric: tabular-nums;
    text-align: right;
  }

  input[type="range"] {
    min-width: 0;
  }

  .number {
    width: 5.5rem;
    background: var(--bg);
    color: var(--text);
    border: 1px solid #2a2d38;
    border-radius: 6px;
    padding: 0.2rem 0.4rem;
    font: inherit;
    font-variant-numeric: tabular-nums;
  }
</style>
