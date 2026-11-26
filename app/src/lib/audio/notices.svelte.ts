// Notices store: things the backend wants the user to hear about that did not come from a command
// (a damaged settings file, an engine that failed to start at launch, a failed tray action).
// They are kept by the backend, so `app_notices()` is read on start and `app://notice` follows;
// each notice shows once (de-duplicated by id) as a toast.
import { audioApi, onNotice } from "./api";
import type { UnlistenFn } from "./backend";
import { attempt } from "./errors";
import { noticeLabel } from "./labels";
import type { AppNotice } from "./types";
import { toast, type ToastVariant } from "$lib/ui/toast/toast.svelte";

/** Notices about the settings file stay until dismissed: they affect whether work is saved. */
const PERSISTENT_DURATION_MS = 0;
const LONG_DURATION_MS = 9000;

const VARIANTS: Record<string, ToastVariant> = {
  settings_recovered: "warn",
  settings_newer_version: "warn",
  settings_unavailable: "danger",
  engine_autostart_failed: "danger",
  launch_at_login_failed: "warn",
  action_failed: "danger",
};
const PERSISTENT_CODES = new Set([
  "settings_recovered",
  "settings_newer_version",
  "settings_unavailable",
  "settings_unreadable",
]);

export class NoticeStore {
  #seen = new Set<number>();
  #unlisten: UnlistenFn | null = null;
  #disposed = false;

  async init(): Promise<void> {
    this.#disposed = false;
    const unlisten = await onNotice((notice) => this.#show(notice));
    if (this.#disposed) {
      unlisten();
      return;
    }
    this.#unlisten = unlisten;
    const kept = await attempt(() => audioApi.notices());
    if (kept.ok) kept.value.forEach((notice) => this.#show(notice));
  }

  dispose(): void {
    this.#disposed = true;
    this.#unlisten?.();
    this.#unlisten = null;
  }

  #show(notice: AppNotice): void {
    if (this.#seen.has(notice.id)) return;
    this.#seen.add(notice.id);
    toast.show({
      message: noticeLabel(notice),
      variant: VARIANTS[notice.code] ?? "info",
      duration: PERSISTENT_CODES.has(notice.code) ? PERSISTENT_DURATION_MS : LONG_DURATION_MS,
    });
  }
}

export const notices = new NoticeStore();
