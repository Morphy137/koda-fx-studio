<script lang="ts">
  import Panel from "$lib/ui/primitives/Panel.svelte";
  import ShortcutRow from "$lib/ui/primitives/ShortcutRow.svelte";

  interface DemoRow {
    id: string;
    label: string;
    description?: string;
    binding: string | null;
    compact?: boolean;
    warning?: string | null;
    error?: string | null;
  }

  let rows = $state<DemoRow[]>([
    {
      id: "bound",
      label: "Toggle voice FX (bound)",
      description: "Switches the master voice FX block on or off.",
      binding: "Ctrl+Shift+F11",
    },
    {
      id: "unbound",
      label: "Mute microphone (unbound)",
      description: "Mutes or unmutes your processed microphone output.",
      binding: null,
    },
    {
      id: "compact",
      label: "Compact pad trigger",
      binding: "Alt+1",
      compact: true,
    },
    {
      id: "warning",
      label: "OS-reserved binding (warning)",
      description: "Shows a non-blocking OS registration warning while keeping the binding.",
      binding: "Super+F9",
      warning: "The operating system refused this shortcut: it is reserved.",
    },
  ]);

  let recordingId = $state<string | null>(null);

  function updateBinding(id: string, next: string | null) {
    recordingId = null;
    rows = rows.map((row) => {
      if (row.id !== id) return row;
      const warning = next?.toLowerCase().startsWith("super+")
        ? "The operating system refused this shortcut: it is reserved."
        : null;
      return { ...row, binding: next, warning, error: null };
    });
  }
</script>

<Panel band="purple">
  {#snippet header()}Shortcut rows{/snippet}
  <div class="g-col">
    <p class="g-label">Bound, unbound, compact, and warning states (click Record to capture)</p>
    <div class="rows">
      {#each rows as row (row.id)}
        <ShortcutRow
          label={row.label}
          description={row.description}
          binding={row.binding}
          compact={row.compact}
          recording={recordingId === row.id}
          warning={row.warning}
          error={row.error}
          recordText="Record"
          cancelText="Cancel"
          recordingText="Press keys…"
          recordingHintText="Press shortcut, Backspace/Delete to clear, Esc to cancel"
          unboundText="Unbound"
          recordAriaLabel="Record shortcut for {row.label}"
          clearAriaLabel="Clear shortcut for {row.label}"
          warningLabel="Shortcut warning"
          onrecord={() => (recordingId = row.id)}
          oncancel={() => (recordingId = null)}
          oncommit={(next) => updateBinding(row.id, next)}
          onclear={() => updateBinding(row.id, null)}
        />
      {/each}
    </div>
  </div>
</Panel>

<style>
  .rows {
    display: grid;
    gap: var(--s-3);
    max-width: 720px;
  }
</style>
