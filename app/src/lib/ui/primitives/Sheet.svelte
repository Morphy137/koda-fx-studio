<script lang="ts">
  // Shared dialog surface behind Modal and Drawer: scrim, focus trap, Escape, return focus.
  import type { Snippet } from "svelte";
  import { hueStyle, type Hue } from "../hue";
  import { focusTrap } from "../layer/focus";
  import { dismissedOnPointerDown, layer, portal, type DismissReason } from "../layer/layers";
  import { fade, popIn, slideIn } from "../motion";
  import IconButton from "./IconButton.svelte";

  export type SheetPlacement = "center" | "left" | "right";

  interface Props {
    open?: boolean;
    placement?: SheetPlacement;
    /** Heading text; also names the dialog. */
    title?: string;
    /** Accessible name when there is no title. */
    label?: string;
    /** Shows a close button with this accessible name. */
    closeLabel?: string;
    /** Colour of the header band; omit for a plain header. */
    hue?: Hue;
    /** "alertdialog" for confirmations that need an answer. */
    role?: "dialog" | "alertdialog";
    /** Escape and scrim click close the sheet. */
    dismissible?: boolean;
    width?: string;
    height?: string;
    bodyPadding?: "md" | "none";
    initialFocus?: HTMLElement | (() => HTMLElement | null | undefined) | null;
    onclose?: (reason: DismissReason | "button") => void;
    header?: Snippet;
    footer?: Snippet;
    children: Snippet;
  }

  const CENTER_ENTER_SCALE = 0.94;

  let {
    open = $bindable(false),
    placement = "center",
    title,
    label,
    closeLabel,
    hue,
    role = "dialog",
    dismissible = true,
    width,
    height,
    bodyPadding = "md",
    initialFocus,
    onclose,
    header,
    footer,
    children,
  }: Props = $props();

  const id = $props.id();
  const titleId = `${id}-title`;
  let scrimArmed = false;

  function onScrimPointerDown() {
    scrimArmed = !dismissedOnPointerDown();
  }

  function onScrimClick() {
    if (!scrimArmed) return;
    scrimArmed = false;
    close("outside");
  }

  function close(reason: DismissReason | "button") {
    if (!dismissible && reason !== "button") return;
    open = false;
    onclose?.(reason);
  }
</script>

{#if open}
  <div
    class="overlay {placement}"
    use:portal
    use:layer={{ kind: "modal", dismissOnOutside: false, onDismiss: close }}
    transition:fade
  >
    <div
      class="scrim"
      role="presentation"
      onpointerdown={onScrimPointerDown}
      onclick={onScrimClick}
    ></div>
    <div
      class={["sheet", hue && "banded", height && "sized-height"]}
      {role}
      aria-modal="true"
      aria-labelledby={title ? titleId : undefined}
      aria-label={title ? undefined : label}
      tabindex="-1"
      style="{hue ? hueStyle(hue) : ''}{width ? `--sheet-width: ${width};` : ''}{height ? `--sheet-height: ${height};` : ''}"
      use:focusTrap={{ initialFocus }}
      transition:popIn|global={{ scale: CENTER_ENTER_SCALE, spring: true }}
    >
      {#if title || header || closeLabel}
        <header class="header">
          {#if title}<h2 id={titleId} class="display title">{title}</h2>{/if}
          {#if header}{@render header()}{/if}
          {#if closeLabel}
            <IconButton
              class="close"
              icon="close"
              label={closeLabel}
              variant={hue ? "solid" : "ghost"}
              size="sm"
              hue={hue ? "ink" : "accent"}
              onclick={() => close("button")}
            />
          {/if}
        </header>
      {/if}
      <div class={["body", bodyPadding === "none" && "pad-none"]}>{@render children()}</div>
      {#if footer}<footer class="footer">{@render footer()}</footer>{/if}
    </div>
  </div>
{/if}

<style>
  .overlay {
    position: fixed;
    inset: 0;
    display: flex;
    padding: var(--s-5);
  }

  .overlay.center {
    align-items: center;
    justify-content: center;
  }

  .overlay.left {
    justify-content: flex-start;
  }

  .overlay.right {
    justify-content: flex-end;
  }

  .scrim {
    position: absolute;
    inset: 0;
    background: var(--scrim);
  }

  .sheet {
    --sheet-width: 480px;
    position: relative;
    display: flex;
    flex-direction: column;
    width: min(var(--sheet-width), 100%);
    max-height: 100%;
    border-radius: var(--r-xl);
    background: var(--surface);
    /* Cards and neutral soft controls on the sheet take the contrasting tone. */
    --nested-fill: var(--surface-2);
    color: var(--ink);
    box-shadow: var(--shadow-pop);
    overflow: hidden;
    overscroll-behavior: contain;
    user-select: text;
  }

  .left .sheet,
  .right .sheet {
    height: 100%;
  }

  .sheet.sized-height {
    height: min(var(--sheet-height), 100%);
  }

  .header {
    display: flex;
    flex: none;
    align-items: center;
    gap: var(--s-3);
    padding: var(--s-4) var(--s-5);
  }

  .banded .header {
    background: var(--c);
    color: var(--on-c);
  }

  .title {
    flex: 1;
    min-width: 0;
    font-size: var(--fs-xl);
    line-height: 1;
    text-box: trim-both cap alphabetic;
  }

  .body {
    flex: 1;
    min-height: 0;
    padding: var(--s-4) var(--s-5) var(--s-5);
    overflow-y: auto;
    overscroll-behavior: contain;
  }

  .body.pad-none {
    padding: 0;
    overflow: hidden;
    display: flex;
    flex-direction: column;
  }

  .footer {
    display: flex;
    flex: none;
    justify-content: flex-end;
    gap: var(--s-3);
    padding: var(--s-4) var(--s-5);
    background: var(--surface-2);
    --nested-fill: var(--surface);
  }
</style>
