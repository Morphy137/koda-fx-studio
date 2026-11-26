<script lang="ts">
  // Value readout that turns into a text field on click (Enter commits, Escape cancels).
  // Used by Knob and Fader; colours come from the --h* variables set by the parent.
  import { tick } from "svelte";

  interface Props {
    text: string;
    /** Emphasised while the owning control is being adjusted. */
    active?: boolean;
    disabled?: boolean;
    /** Accessible name of the button that starts editing (supplied by the caller). */
    editLabel?: string;
    /** Receives the raw typed text. */
    oncommit: (text: string) => void;
  }

  let { text, active = false, disabled = false, editLabel, oncommit }: Props = $props();

  let editing = $state(false);
  let draft = $state("");
  let input: HTMLInputElement | undefined = $state();

  async function startEditing() {
    if (disabled) return;
    draft = text;
    editing = true;
    await tick();
    input?.focus();
    input?.select();
  }

  function finish(commit: boolean) {
    if (!editing) return;
    editing = false;
    if (commit) oncommit(draft);
  }

  function onKeyDown(event: KeyboardEvent) {
    if (event.key === "Enter") {
      event.preventDefault();
      finish(true);
    } else if (event.key === "Escape") {
      event.preventDefault();
      finish(false);
    }
    event.stopPropagation();
  }
</script>

{#if editing}
  <input
    bind:this={input}
    bind:value={draft}
    class="field"
    type="text"
    inputmode="decimal"
    autocomplete="off"
    spellcheck="false"
    aria-label={editLabel}
    onkeydown={onKeyDown}
    onblur={() => finish(true)}
  />
{:else}
  <button
    class="readout"
    class:active
    type="button"
    {disabled}
    aria-label={editLabel ? `${editLabel} ${text}` : undefined}
    onclick={startEditing}
  >
    {text}
  </button>
{/if}

<style>
  .readout,
  .field {
    font: inherit;
    font-family: var(--font-mono);
    font-size: var(--fs-sm);
    font-variant-numeric: tabular-nums;
    line-height: 1.2;
    inline-size: 8ch;
    padding: 2px var(--s-2);
    border: 0;
    border-radius: var(--r-xs);
    text-align: center;
    white-space: nowrap;
    box-sizing: content-box;
  }

  .readout {
    position: relative;
    background: transparent;
    color: var(--ink);
    cursor: text;
    transition:
      transform var(--dur-2) var(--ease-spring),
      background-color var(--dur-2) var(--ease-out),
      color var(--dur-2) var(--ease-out);
  }

  /* Invisible padding so the click target reaches 32 px without changing layout. */
  .readout::after {
    content: "";
    position: absolute;
    inset: -7px -4px;
  }

  .readout:hover:not(:disabled) {
    background: var(--surface);
  }

  .readout:focus-visible {
    outline: none;
    box-shadow: var(--focus-ring);
  }

  .readout.active {
    background: var(--h, var(--accent));
    color: var(--on-h, var(--on-accent));
    box-shadow: 0 var(--lift-1) 0 var(--h-deep, var(--accent-deep));
    transform: scale(1.1);
  }

  .readout:disabled {
    cursor: not-allowed;
  }

  .field {
    background: var(--sunken);
    color: var(--on-sunken);
    outline: none;
    box-shadow: 0 var(--lift-1) 0 var(--h-deep, var(--accent-deep));
  }

  .field:focus-visible {
    box-shadow: var(--focus-ring);
  }
</style>
