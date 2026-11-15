// Imperative toast API: `toast.show({...})`, `toast.ok("Saved")`, ...
// The host is mounted into the layer root on first use. Text comes from the caller;
// call `toast.configure({ dismissLabel, regionLabel })` once with localised strings.
import { mount } from "svelte";
import { layerRoot } from "../layer/layers";
import type { IconName } from "../icons/shapes";
import ToastHost from "./ToastHost.svelte";

export type ToastVariant = "ok" | "warn" | "danger" | "info";

export interface ToastAction {
  label: string;
  onclick: () => void;
}

export interface ToastOptions {
  message: string;
  title?: string;
  variant?: ToastVariant;
  /** Auto-dismiss delay in ms; 0 keeps the toast until dismissed. */
  duration?: number;
  action?: ToastAction;
  icon?: IconName;
}

export interface ToastItem extends ToastOptions {
  id: number;
  variant: ToastVariant;
  duration: number;
}

export interface ToastConfig {
  /** Accessible name of the close button; without it no close button is shown. */
  dismissLabel: string;
  /** Accessible name of the toast region. */
  regionLabel: string;
  /** Most toasts visible at once; the oldest is dismissed first. */
  limit: number;
}

const DEFAULT_DURATION_MS = 5000;
const DEFAULT_LIMIT = 4;

export const DEFAULT_ICONS: Record<ToastVariant, IconName> = {
  ok: "check",
  warn: "warning",
  danger: "error",
  info: "info",
};

export const toastState = $state<{ items: ToastItem[]; config: ToastConfig }>({
  items: [],
  config: { dismissLabel: "", regionLabel: "", limit: DEFAULT_LIMIT },
});

let nextId = 1;
let hostMounted = false;

function ensureHost() {
  if (hostMounted) return;
  hostMounted = true;
  mount(ToastHost, { target: layerRoot() });
}

function show(options: ToastOptions): number {
  ensureHost();
  const item: ToastItem = {
    ...options,
    id: nextId++,
    variant: options.variant ?? "info",
    duration: options.duration ?? DEFAULT_DURATION_MS,
  };
  toastState.items.push(item);
  while (toastState.items.length > toastState.config.limit) toastState.items.shift();
  return item.id;
}

function dismiss(id: number) {
  const index = toastState.items.findIndex((item) => item.id === id);
  if (index >= 0) toastState.items.splice(index, 1);
}

function shorthand(variant: ToastVariant) {
  return (message: string, options: Omit<ToastOptions, "message" | "variant"> = {}) =>
    show({ ...options, message, variant });
}

export const toast = {
  show,
  ok: shorthand("ok"),
  warn: shorthand("warn"),
  danger: shorthand("danger"),
  info: shorthand("info"),
  dismiss,
  clear() {
    toastState.items.length = 0;
  },
  configure(config: Partial<ToastConfig>) {
    Object.assign(toastState.config, config);
  },
};
