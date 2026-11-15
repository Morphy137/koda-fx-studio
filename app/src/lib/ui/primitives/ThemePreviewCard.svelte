<script lang="ts">
  import type { HTMLButtonAttributes } from "svelte/elements";
  import { press } from "../motion";
  import type { AccentId, ThemeId } from "../theme.svelte";

  interface Props extends Omit<HTMLButtonAttributes, "children"> {
    /** The theme to preview; its colours are shown whatever theme is active. */
    theme: ThemeId;
    accent?: AccentId;
    /** Localised theme name shown under the preview. */
    label: string;
    selected?: boolean;
  }

  let { theme, accent = "orange", label, selected = false, class: className, ...rest }: Props = $props();
</script>

<button
  type="button"
  class={["card", selected && "selected", className]}
  aria-pressed={selected}
  use:press
  {...rest}
>
  <!-- Scoping data-theme re-resolves every token for this subtree only. -->
  <span class="mock" data-theme={theme} data-accent={accent} aria-hidden="true">
    <span class="rail">
      <span class="rail-item on"></span>
      <span class="rail-item"></span>
      <span class="rail-item"></span>
    </span>
    <span class="stage">
      <span class="panel">
        <span class="bars">
          <span style="height: 40%; background: var(--green)"></span>
          <span style="height: 75%; background: var(--blue)"></span>
          <span style="height: 55%; background: var(--yellow)"></span>
          <span style="height: 90%; background: var(--red)"></span>
        </span>
      </span>
      <span class="row">
        <span class="switch"></span>
        <span class="pill"></span>
      </span>
    </span>
  </span>
  <span class="name display-sm">{label}</span>
  <span class="mark" aria-hidden="true"></span>
</button>

<style>
  .card {
    position: relative;
    display: grid;
    gap: var(--s-2);
    padding: var(--s-2) var(--s-2) var(--s-3);
    border-radius: var(--r-lg);
    /* On a panel the card takes the panel's contrasting tone, so an unselected card stays visible. */
    background: var(--nested-fill, var(--surface));
    box-shadow: 0 var(--lift-2) 0 var(--shadow-color);
    text-align: center;
    transition:
      transform var(--dur-3) var(--ease-spring),
      box-shadow var(--dur-3) var(--ease-spring);
  }

  .card:hover {
    transform: translateY(calc(var(--lift-1) * -1));
  }

  .card[data-pressed="true"] {
    transform: translateY(var(--lift-1));
  }

  .card:focus-visible {
    box-shadow:
      var(--focus-ring),
      0 var(--lift-2) 0 var(--shadow-color);
  }

  .card.selected {
    background: var(--accent);
    color: var(--on-accent);
    box-shadow: 0 var(--lift-2) 0 var(--accent-deep);
  }

  .mark {
    position: absolute;
    top: var(--s-3);
    right: var(--s-3);
    width: 22px;
    height: 22px;
    border-radius: var(--r-pill);
    background: var(--thumb);
    box-shadow: 0 var(--lift-1) 0 var(--thumb-deep);
    opacity: 0;
    transform: scale(0.4);
    transition:
      opacity var(--dur-2) var(--ease-out),
      transform var(--dur-3) var(--ease-spring);
  }

  .selected .mark {
    opacity: 1;
    transform: none;
  }

  .selected .mark::after {
    content: "";
    position: absolute;
    left: 7px;
    top: 4px;
    width: 6px;
    height: 10px;
    border: solid var(--accent-deep);
    border-width: 0 3px 3px 0;
    border-radius: 1px;
    transform: rotate(45deg);
  }

  .mock {
    display: flex;
    gap: var(--s-2);
    height: 96px;
    padding: var(--s-2);
    border-radius: var(--r-md);
    background: var(--bg);
    color: var(--ink);
    overflow: hidden;
  }

  .rail {
    display: grid;
    align-content: start;
    gap: 5px;
    width: 18px;
  }

  .rail-item {
    height: 14px;
    border-radius: 5px;
    background: var(--surface-2);
  }

  .rail-item.on {
    background: var(--accent);
    box-shadow: 0 2px 0 var(--accent-deep);
  }

  .stage {
    display: grid;
    flex: 1;
    grid-template-rows: 1fr auto;
    gap: var(--s-2);
    min-width: 0;
  }

  .panel {
    display: flex;
    align-items: flex-end;
    padding: 6px;
    border-radius: 8px;
    background: var(--sunken);
  }

  .bars {
    display: flex;
    align-items: flex-end;
    gap: 4px;
    width: 100%;
    height: 100%;
  }

  .bars > span {
    flex: 1;
    border-radius: 3px;
  }

  .row {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .switch {
    width: 26px;
    height: 14px;
    border-radius: var(--r-pill);
    background: var(--accent);
    box-shadow: inset -10px 0 0 -3px var(--thumb);
  }

  .pill {
    flex: 1;
    height: 12px;
    border-radius: var(--r-pill);
    background: var(--surface);
  }

  .name {
    font-size: var(--fs-md);
  }
</style>
