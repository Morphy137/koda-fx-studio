<script lang="ts">
  import type { HTMLInputAttributes } from "svelte/elements";
  import type { Hue } from "../hue";
  import TextField from "./TextField.svelte";

  interface Props extends Omit<HTMLInputAttributes, "size" | "value" | "type"> {
    value?: string;
    /** Accessible name of the search landmark and the input. */
    label: string;
    clearLabel: string;
    iconHue?: Hue;
    size?: "md" | "lg";
    /** Fires on Enter with the current text. */
    onsearch?: (value: string) => void;
  }

  let {
    value = $bindable(""),
    label,
    clearLabel,
    iconHue = "accent",
    size = "md",
    onsearch,
    onkeydown,
    class: className,
    ...rest
  }: Props = $props();

  function handleKeydown(event: KeyboardEvent & { currentTarget: EventTarget & HTMLInputElement }) {
    onkeydown?.(event);
    if (event.key === "Enter" && !event.defaultPrevented) onsearch?.(value);
  }
</script>

<div role="search" class={className}>
  <TextField
    bind:value
    type="search"
    icon="search"
    {iconHue}
    {size}
    clearable
    {clearLabel}
    aria-label={label}
    autocomplete="off"
    spellcheck={false}
    onkeydown={handleKeydown}
    {...rest}
  />
</div>
