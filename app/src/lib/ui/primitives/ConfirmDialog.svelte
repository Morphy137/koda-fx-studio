<script lang="ts">
  import type { Hue } from "../hue";
  import Button from "./Button.svelte";
  import Modal from "./Modal.svelte";

  interface Props {
    title: string;
    message?: string;
    confirmLabel: string;
    cancelLabel: string;
    /** Styles the confirm button as destructive and focuses Cancel first. */
    danger?: boolean;
    hue?: Hue;
    onresolve: (confirmed: boolean) => void;
  }

  let { title, message, confirmLabel, cancelLabel, danger = false, hue, onresolve }: Props = $props();

  let open = $state(true);
  let cancelButton: HTMLButtonElement | undefined = $state();
  let confirmButton: HTMLButtonElement | undefined = $state();

  function resolve(confirmed: boolean) {
    if (!open) return;
    open = false;
    onresolve(confirmed);
  }
</script>

<Modal
  bind:open
  {title}
  size="sm"
  role="alertdialog"
  hue={hue ?? (danger ? "danger" : "accent")}
  initialFocus={() => (danger ? cancelButton : confirmButton)}
  onclose={() => resolve(false)}
>
  {#if message}<p class="message">{message}</p>{/if}
  {#snippet footer()}
    <Button bind:ref={cancelButton} variant="soft" hue="neutral" onclick={() => resolve(false)}>{cancelLabel}</Button>
    <Button bind:ref={confirmButton} hue={danger ? "danger" : "accent"} onclick={() => resolve(true)}>
      {confirmLabel}
    </Button>
  {/snippet}
</Modal>

<style>
  .message {
    color: var(--ink-soft);
  }
</style>
