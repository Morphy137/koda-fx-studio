<script lang="ts">
  // One diagnostic number: a quiet tinted tile with the value in the mono face.
  import { hueStyle, type Hue } from "$lib/ui";

  interface Props {
    label: string;
    value: string;
    hue?: Hue;
    /** Marks a value that deserves attention (a count above zero). */
    alert?: boolean;
  }

  let { label, value, hue = "blue", alert = false }: Props = $props();
</script>

<div class={["tile", alert && "alert"]} style={hueStyle(alert ? "warn" : hue)}>
  <span class="value mono">{value}</span>
  <span class="label display-sm">{label}</span>
</div>

<style>
  .tile {
    display: grid;
    gap: var(--s-1);
    padding: var(--s-3) var(--s-4);
    border-radius: var(--r-lg);
    background: var(--c-soft);
    color: var(--ink);
    transition: background-color var(--dur-3) var(--ease-out);
  }

  .value {
    font-size: var(--fs-xl);
    font-weight: 600;
  }

  .label {
    color: var(--ink-soft);
    font-size: var(--fs-xs);
  }

  .alert {
    background: var(--c);
    color: var(--on-c);
  }

  .alert .label {
    color: inherit;
  }
</style>
