// Tooltip as a Svelte attachment, for elements whose component forwards `...rest` to its root
// (`<Button {@attach tip({ text, shortcut })}>`): the design system's `tooltip` is an action,
// and actions cannot be passed through a component's props.
import type { Attachment } from "svelte/attachments";
import { tooltip, type TooltipOptions } from "$lib/ui";

export function tip(options: TooltipOptions): Attachment<HTMLElement> {
  return (node) => {
    const action = tooltip(node, options);
    return () => action?.destroy?.();
  };
}
