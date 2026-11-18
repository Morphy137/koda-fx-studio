<script lang="ts">
  import type { HTMLInputAttributes } from "svelte/elements";
  import { hueStyle, type Hue } from "../hue";
  import Icon from "../icons/Icon.svelte";
  import type { IconName } from "../icons/shapes";

  /** `class` and `style` go to the root; every other attribute goes to the <input>. */
  interface Props extends Omit<HTMLInputAttributes, "size" | "value"> {
    value?: string;
    /** Visible label above the field. */
    label?: string;
    hint?: string;
    /** Error message (string) or a bare invalid flag (true). */
    error?: string | boolean;
    icon?: IconName;
    /** Fill the icon block with this hue (e.g. the red search block in the reference kit). */
    iconHue?: Hue;
    /** Shows a clear button when there is text; `clearLabel` is its accessible name. */
    clearable?: boolean;
    clearLabel?: string;
    size?: "md" | "lg";
    inputElement?: HTMLInputElement;
    /** Fires after the clear button emptied the field. */
    onclear?: () => void;
  }

  const ICON_SIZE = 20;

  let {
    value = $bindable(""),
    label,
    hint,
    error,
    icon,
    iconHue,
    clearable = false,
    clearLabel,
    size = "md",
    disabled = false,
    inputElement = $bindable(),
    onclear,
    class: className,
    style,
    id,
    ...rest
  }: Props = $props();

  const generatedId = $props.id();
  const inputId = $derived(id ?? `${generatedId}-input`);
  const messageId = $derived(`${generatedId}-message`);
  const invalid = $derived(Boolean(error));
  const message = $derived(typeof error === "string" && error ? error : hint);

  function clear() {
    value = "";
    inputElement?.focus();
    onclear?.();
  }
</script>

<div class={["field", size, className]} {style}>
  {#if label}
    <label class="label eyebrow" for={inputId}>{label}</label>
  {/if}
  <div class={["control", invalid && "invalid", disabled && "hatched"]}>
    {#if icon}
      <span class="icon" style={iconHue ? hueStyle(iconHue) : undefined} data-filled={iconHue ? "" : undefined}>
        <Icon name={icon} size={ICON_SIZE} />
      </span>
    {/if}
    <input
      bind:this={inputElement}
      bind:value
      id={inputId}
      {disabled}
      aria-invalid={invalid || undefined}
      aria-describedby={message ? messageId : undefined}
      {...rest}
    />
    {#if clearable && value && !disabled}
      <button type="button" class="clear" aria-label={clearLabel} onclick={clear}>
        <Icon name="close" size={16} />
      </button>
    {/if}
  </div>
  {#if message}
    <p id={messageId} class={["message", invalid && "error"]}>
      {#if invalid}<Icon name="warning" size={16} />{/if}
      <span>{message}</span>
    </p>
  {/if}
</div>

<style>
  .field {
    --height: var(--ctl-md);
    display: grid;
    gap: var(--s-1);
    min-width: 0;
  }

  .lg {
    --height: var(--ctl-lg);
  }

  .label {
    padding-left: var(--s-2);
  }

  .control {
    display: flex;
    align-items: center;
    gap: var(--s-2);
    min-height: var(--height);
    padding: 0 var(--s-4);
    border-radius: var(--r-md);
    background: var(--sunken);
    color: var(--on-sunken);
    box-shadow: 0 var(--lift-1) 0 var(--shadow-color);
    transition: box-shadow var(--dur-2) var(--ease-out);
  }

  .control:has(.icon[data-filled]) {
    padding-left: 0;
  }

  .control:focus-within {
    box-shadow:
      var(--focus-ring),
      0 var(--lift-1) 0 var(--shadow-color);
  }

  .control.invalid {
    box-shadow: 0 var(--lift-2) 0 var(--danger-deep);
  }

  .control.invalid:focus-within {
    box-shadow:
      var(--focus-ring),
      0 var(--lift-2) 0 var(--danger-deep);
  }

  .icon {
    display: grid;
    place-items: center;
    flex: none;
    color: var(--on-sunken-soft);
  }

  .icon[data-filled] {
    align-self: stretch;
    width: var(--height);
    border-radius: var(--r-md) 0 0 var(--r-md);
    background: var(--c);
    color: var(--on-c);
  }

  input {
    flex: 1;
    min-width: 0;
    height: var(--height);
    padding: 0;
    border: 0;
    outline: 0;
    background: transparent;
    color: inherit;
    caret-color: var(--accent);
    font-size: var(--fs-md);
  }

  input::placeholder {
    color: var(--on-sunken-soft);
    opacity: 1;
  }

  input::-webkit-search-cancel-button {
    display: none;
  }

  input::selection {
    background: var(--accent);
    color: var(--on-accent);
  }

  .control.hatched input,
  .control.hatched .icon {
    color: var(--ink-faint);
    cursor: not-allowed;
  }

  .clear {
    display: grid;
    place-items: center;
    flex: none;
    width: 24px;
    height: 24px;
    margin-right: calc(var(--s-1) * -1);
    border-radius: var(--r-pill);
    color: var(--on-sunken-soft);
    transition:
      background-color var(--dur-2) var(--ease-out),
      color var(--dur-2) var(--ease-out);
  }

  .clear:hover {
    background: var(--sunken-2);
    color: var(--on-sunken);
  }

  .message {
    display: flex;
    align-items: flex-start;
    gap: var(--s-1);
    padding-left: var(--s-2);
    font-size: var(--fs-sm);
    color: var(--ink-soft);
  }

  .message.error {
    color: var(--ink);
  }

  .message.error :global(svg) {
    color: var(--danger);
    margin-top: 1px;
  }
</style>
