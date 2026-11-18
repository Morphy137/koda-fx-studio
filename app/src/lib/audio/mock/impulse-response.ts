// Mock of the convolution reverb's impulse-response slots, for the browser preview. There is no
// native file dialog here: each import "picks" the next file of a short fixed list, which
// includes one the backend would refuse.
import type { ImpulseResponseInfo, ServiceError } from "../types";
import { IR_SLOT_OPTIONS } from "./fixtures";

type Args = Record<string, unknown>;

const SLOT_IDS = IR_SLOT_OPTIONS.filter((id) => id !== "none");
const FAKE_PICKS: ReadonlyArray<{ name: string; duration_s: number; error?: string }> = [
  { name: "Stairwell", duration_s: 2.4 },
  { name: "Spring tank", duration_s: 1.6 },
  { name: "notes", duration_s: 0, error: "audio.ir_unsupported_format" },
  { name: "Empty hall", duration_s: 5.8 },
];

const fail = (code: string, message = code): ServiceError => ({ code, message });

export class ImpulseResponseMock {
  #slots = new Map<string, ImpulseResponseInfo>(
    SLOT_IDS.map((id) => [id, { id, name: null, duration_s: null, status: "empty" }]),
  );
  #nextPick = 0;

  constructor() {
    this.#slots.set("slot_1", { id: "slot_1", name: "Large church", duration_s: 3.2, status: "ready" });
    this.#slots.set("slot_3", { id: "slot_3", name: "Old tape room", duration_s: null, status: "missing" });
  }

  commands(): Record<string, (args: Args) => unknown> {
    return {
      ir_list: () => [...this.#slots.values()],
      ir_import: (args) => this.#import(String(args.slot)),
      ir_remove: (args) => this.#remove(String(args.slot)),
    };
  }

  #slot(id: string): ImpulseResponseInfo {
    const slot = this.#slots.get(id);
    if (!slot) throw fail("audio.ir_unknown_slot", id);
    return slot;
  }

  #import(id: string): ImpulseResponseInfo {
    this.#slot(id);
    const pick = FAKE_PICKS[this.#nextPick % FAKE_PICKS.length];
    this.#nextPick += 1;
    if (pick.error) throw fail(pick.error);
    const info: ImpulseResponseInfo = { id, name: pick.name, duration_s: pick.duration_s, status: "ready" };
    this.#slots.set(id, info);
    return info;
  }

  #remove(id: string): void {
    this.#slot(id);
    this.#slots.set(id, { id, name: null, duration_s: null, status: "empty" });
  }
}
