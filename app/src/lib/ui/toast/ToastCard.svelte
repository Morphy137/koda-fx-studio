<script lang="ts">
  import { hueStyle } from "../hue";
  import Icon from "../icons/Icon.svelte";
  import { DEFAULT_ICONS, type ToastItem } from "./toast.svelte";

  interface Props {
    item: ToastItem;
    dismissLabel: string;
    ondismiss: () => void;
  }

  const ICON_SIZE = 22;

  let { item, dismissLabel, ondismiss }: Props = $props();

  const timed = $derived(item.duration > 0);

  function runAction() {
    item.action?.onclick();
    ondismiss();
  }
</script>

<div class="toast" style={hueStyle(item.variant)} role={item.variant === "danger" ? "alert" : "status"}>
  <span class="icon"><Icon name={item.icon ?? DEFAULT_ICONS[item.variant]} size={ICON_SIZE} /></span>
  <div class="content">
    {#if item.title}<p class="display-sm title">{item.title}</p>{/if}
    <p class="message">{item.message}</p>
    {#if item.action}
      <button type="button" class="action" onclick={runAction}>{item.action.label}</button>
    {/if}
  </div>
  {#if dismissLabel}
    <button type="button" class="close" aria-label={dismissLabel} onclick={ondismiss}>
      <Icon name="close" size={16} />
    </button>
  {/if}
  {#if timed}
    <span
      class="bar"
      aria-hidden="true"
      style:animation-duration="{item.duration}ms"
      onanimationend={ondismiss}
    ></span>
  {/if}
</div>

<style>
  .toast {
    position: relative;
    display: flex;
    align-items: flex-start;
    gap: var(--s-3);
    padding: var(--s-4) var(--s-4) var(--s-4) var(--s-4);
    border-radius: var(--r-lg);
    background: var(--c);
    color: var(--on-c);
    box-shadow:
      0 var(--lift-2) 0 var(--c-deep),
      0 14px 28px -10px var(--scrim);
    overflow: hidden;
    user-select: text;
  }

  .icon {
    display: grid;
    flex: none;
    margin-top: 1px;
  }

  .content {
    display: grid;
    flex: 1;
    gap: var(--s-1);
    min-width: 0;
    justify-items: start;
  }

  .message {
    font-size: var(--fs-md);
    line-height: 1.35;
  }

  .action {
    margin-top: var(--s-2);
    padding: var(--s-1) var(--s-3);
    min-height: var(--ctl-sm);
    border-radius: var(--r-pill);
    background: color-mix(in srgb, var(--on-c) 22%, transparent);
    font-family: var(--font-display);
    font-stretch: var(--display-stretch);
    font-weight: 700;
    letter-spacing: var(--display-tracking);
    text-transform: uppercase;
    transition: background-color var(--dur-2) var(--ease-out);
  }

  .action:hover {
    background: color-mix(in srgb, var(--on-c) 36%, transparent);
  }

  .close {
    display: grid;
    place-items: center;
    flex: none;
    width: var(--ctl-sm);
    height: var(--ctl-sm);
    margin: calc(var(--s-2) * -1) calc(var(--s-2) * -1) 0 0;
    border-radius: var(--r-pill);
    transition: background-color var(--dur-2) var(--ease-out);
  }

  .close:hover {
    background: color-mix(in srgb, var(--on-c) 22%, transparent);
  }

  .bar {
    position: absolute;
    inset: auto 0 0 0;
    height: 4px;
    background: color-mix(in srgb, var(--on-c) 55%, transparent);
    transform-origin: left center;
    animation: toast-shrink linear forwards;
  }

  .toast:hover .bar,
  .toast:focus-within .bar {
    animation-play-state: paused;
  }

  @keyframes toast-shrink {
    to {
      transform: scaleX(0);
    }
  }
</style>
