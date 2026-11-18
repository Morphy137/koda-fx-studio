// Data model for Menu and ContextMenu. Menus are described by plain objects so a
// screen can derive them from its state; all text comes from the caller.
import type { IconName } from "../icons/shapes";

interface MenuEntryBase {
  id: string;
  label: string;
  icon?: IconName;
  /** Secondary line under the label (a short reason); wraps to two lines at most. */
  description?: string;
  /** Shortcut hint shown on the right, e.g. "Ctrl+S". Display only. */
  shortcut?: string;
  disabled?: boolean;
  danger?: boolean;
}

export interface MenuAction extends MenuEntryBase {
  kind?: "item";
  onselect?: () => void;
  /** Keep the menu open after selecting. */
  keepOpen?: boolean;
}

export interface MenuCheckbox extends MenuEntryBase {
  kind: "checkbox";
  checked: boolean;
  /** Receives the new checked state. */
  onselect?: (checked: boolean) => void;
  keepOpen?: boolean;
}

export interface MenuRadio extends MenuEntryBase {
  kind: "radio";
  checked: boolean;
  onselect?: () => void;
  keepOpen?: boolean;
}

export interface MenuSubmenu extends MenuEntryBase {
  kind: "submenu";
  items: MenuItem[];
}

export interface MenuSeparator {
  kind: "separator";
  id?: string;
}

export interface MenuHeading {
  kind: "heading";
  label: string;
  id?: string;
}

export type MenuItem = MenuAction | MenuCheckbox | MenuRadio | MenuSubmenu | MenuSeparator | MenuHeading;
export type MenuEntry = Exclude<MenuItem, MenuSeparator | MenuHeading>;

export function isEntry(item: MenuItem): item is MenuEntry {
  return item.kind !== "separator" && item.kind !== "heading";
}
