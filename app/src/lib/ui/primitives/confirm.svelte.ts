// Imperative confirm dialog: `await confirmDialog({...})` resolves true / false.
// The dialog is mounted into the layer root on demand and removed after its exit animation.
import { mount, unmount } from "svelte";
import type { Hue } from "../hue";
import { layerRoot } from "../layer/layers";
import { tokenMs } from "../motion";
import ConfirmDialog from "./ConfirmDialog.svelte";

export interface ConfirmOptions {
  title: string;
  message?: string;
  confirmLabel: string;
  cancelLabel: string;
  danger?: boolean;
  hue?: Hue;
}

const UNMOUNT_GRACE_MS = 80;

export function confirmDialog(options: ConfirmOptions): Promise<boolean> {
  return new Promise((resolve) => {
    const instance = mount(ConfirmDialog, {
      target: layerRoot(),
      intro: true,
      props: {
        ...options,
        onresolve: (confirmed: boolean) => {
          resolve(confirmed);
          setTimeout(() => void unmount(instance), tokenMs("--dur-4") + UNMOUNT_GRACE_MS);
        },
      },
    });
  });
}
