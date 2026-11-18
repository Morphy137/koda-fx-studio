// Simulated Windows capture level of the active microphone, with the range measured on the
// Fifine K688 (0 to 16 dB). `window.__micHardware.external(db, muted)` imitates a change made
// from the Windows Sound panel, and `window.__micHardware.unsupported(true)` hides the control.
import type { MicHardwareView } from "../mic-hardware.svelte";

const MIN_DB = 0;
const MAX_DB = 16;
const STEP_DB = 1 / 256;
const MOCK_ENDPOINT_ID = "mock-capture-k688";

export function createMicHardwareMock(emit: (event: string, payload: unknown) => void) {
  let db = MAX_DB;
  let muted = false;
  let unsupported = false;

  const view = (): MicHardwareView =>
    unsupported
      ? { status: "unsupported", endpoint_id: MOCK_ENDPOINT_ID, detail: "no volume control", level: null }
      : {
          status: "ready",
          endpoint_id: MOCK_ENDPOINT_ID,
          detail: null,
          level: { db, scalar: (db - MIN_DB) / (MAX_DB - MIN_DB), muted, min_db: MIN_DB, max_db: MAX_DB, step_db: STEP_DB },
        };
  const publish = () => {
    const next = view();
    emit("mic-hardware://changed", next);
    return next;
  };

  if (typeof window !== "undefined") {
    (window as unknown as Record<string, unknown>).__micHardware = {
      external: (nextDb: number, nextMuted: boolean) => {
        db = nextDb;
        muted = nextMuted;
        publish();
      },
      unsupported: (value: boolean) => {
        unsupported = value;
        publish();
      },
    };
  }

  return {
    mic_hardware_get: () => view(),
    mic_hardware_set_level_db: (args: Record<string, unknown>) => {
      const requested = Number(args.db);
      const snapped = Math.round((requested - MIN_DB) / STEP_DB) * STEP_DB + MIN_DB;
      db = Math.min(MAX_DB, Math.max(MIN_DB, snapped));
      return publish();
    },
    mic_hardware_set_muted: (args: Record<string, unknown>) => {
      muted = Boolean(args.muted);
      return publish();
    },
  };
}
