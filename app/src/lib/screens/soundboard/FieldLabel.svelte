<script lang="ts">
  // The caption of an editor field: its name and, when given, an info button whose popover holds
  // the explanation (descriptions live behind the info button, not beside the caption).
  import { t } from "$lib/i18n/index.svelte";
  import { IconButton, InfoPopover } from "$lib/ui";

  interface Props {
    /** Id of the caption element, for `aria-labelledby` on the control. */
    id: string;
    label: string;
    info?: string;
  }

  let { id, label, info }: Props = $props();

  let anchor = $state<HTMLButtonElement | undefined>(undefined);
  let open = $state(false);
</script>

<div class="caption">
  <span {id} class="display label">{label}</span>
  {#if info}
    <IconButton
      bind:ref={anchor}
      icon="info"
      size="sm"
      variant="ghost"
      hue="neutral"
      label={t("presets.info_label", { name: label })}
      aria-expanded={open}
      aria-haspopup="dialog"
      onclick={() => (open = !open)}
    />
    <InfoPopover bind:open anchor={anchor ?? null} label={t("presets.info_label", { name: label })} title={label}>
      {info}
    </InfoPopover>
  {/if}
</div>

<style>
  .caption {
    display: flex;
    align-items: center;
    gap: var(--s-1);
    min-height: var(--ctl-sm);
  }

  .label {
    font-size: var(--fs-lg);
  }
</style>
