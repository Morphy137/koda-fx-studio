// Global keyboard shortcuts: Ctrl+M mute, Ctrl+B sidebar, Ctrl+1..7 destinations.
import { navItemForShortcut } from "./nav";

export interface ShortcutActions {
  toggleMute(): void;
  toggleSidebar(): void;
  navigate(path: string): void;
}

export const MUTE_SHORTCUT = "Ctrl+M";
export const SIDEBAR_SHORTCUT = "Ctrl+B";

/** Runs the action bound to a Ctrl+<key> press; does nothing for any other key. */
export function handleGlobalShortcut(event: KeyboardEvent, actions: ShortcutActions): void {
  if (!(event.ctrlKey || event.metaKey) || event.altKey || event.shiftKey || event.repeat) return;
  const key = event.key.toLowerCase();
  if (key === "m") {
    event.preventDefault();
    actions.toggleMute();
    return;
  }
  if (key === "b") {
    event.preventDefault();
    actions.toggleSidebar();
    return;
  }
  const destination = navItemForShortcut(key);
  if (destination) {
    event.preventDefault();
    actions.navigate(destination.path);
  }
}
