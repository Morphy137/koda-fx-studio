// The application's destinations: one table drives the sidebar, the Ctrl+1..7 shortcuts and the
// route-aware helpers.
import type { Hue, IconName } from "$lib/ui";

export interface NavItem {
  id: string;
  path: string;
  icon: IconName;
  hue: Hue;
  /** Dictionary key of the label (`nav.<id>`). */
  labelKey: string;
  /** Key pressed together with Ctrl to open it. */
  shortcut: string;
}

export const NAV_ITEMS: readonly NavItem[] = [
  { id: "home", path: "/", icon: "home", hue: "accent", labelKey: "nav.home", shortcut: "1" },
  { id: "voice", path: "/voice", icon: "microphone", hue: "red", labelKey: "nav.voice", shortcut: "2" },
  { id: "effects", path: "/effects", icon: "wand", hue: "purple", labelKey: "nav.effects", shortcut: "3" },
  { id: "soundboard", path: "/soundboard", icon: "pads", hue: "yellow", labelKey: "nav.soundboard", shortcut: "4" },
  { id: "mixer", path: "/mixer", icon: "faders", hue: "blue", labelKey: "nav.mixer", shortcut: "5" },
  { id: "device", path: "/device", icon: "usb", hue: "green", labelKey: "nav.device", shortcut: "6" },
  { id: "settings", path: "/settings", icon: "gear", hue: "ink", labelKey: "nav.settings", shortcut: "7" },
];

export const SETTINGS_PATH = "/settings";

/** Whether `pathname` belongs to the destination (the root only matches itself). */
export function isActivePath(item: NavItem, pathname: string): boolean {
  return item.path === "/" ? pathname === "/" : pathname === item.path || pathname.startsWith(`${item.path}/`);
}

export function navItemForShortcut(key: string): NavItem | undefined {
  return NAV_ITEMS.find((item) => item.shortcut === key);
}

/**
 * Link to the Voice screen. A chain module id travels in the URL hash (`/voice#compressor`): the
 * Voice screen reads `page.url.hash` to focus that module, and the browser scrolls to an element
 * whose `id` equals the module id for free.
 */
export function voiceHref(moduleId?: string): string {
  return moduleId ? `/voice#${moduleId}` : "/voice";
}
