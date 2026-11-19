// Mock of the convolution reverb's dynamic impulse-response library for browser dev preview.
// Initialises with realistic items (including a >50-char name for truncation testing and broken
// status items) and yields endless fake file picks on add/replace, including one unsupported error.
import type { ImpulseResponseInfo, ServiceError } from "../types";

type Args = Record<string, unknown>;

interface ImpulseResponseMockOptions {
  onRemove?: (id: string) => void;
}

const MAX_IR_ID_CHARS = 48;
const NO_IR_ID = "none";
const DEFAULT_IR_ID_BASE = "ir";

const INITIAL_ITEMS: ReadonlyArray<ImpulseResponseInfo> = [
  {
    id: "large_church",
    name: "Large church",
    duration_s: 3.2,
    status: "ready",
  },
  {
    id: "cathedral_grand_stone_vault_48khz_stereo_long_tail_ir",
    name: "Cathedral Grand Stone Vault 48kHz Stereo Long Tail Impulse",
    duration_s: 4.8,
    status: "ready",
  },
  {
    id: "old_tape_room",
    name: "Old tape room",
    duration_s: null,
    status: "missing",
  },
  {
    id: "damaged_spring_tank",
    name: "Damaged spring tank",
    duration_s: null,
    status: "unreadable",
  },
];

const FAKE_PICKS: ReadonlyArray<{ name: string; duration_s: number; error?: string }> = [
  { name: "Stairwell", duration_s: 2.4 },
  { name: "Spring tank", duration_s: 1.6 },
  { name: "notes", duration_s: 0, error: "audio.ir_unsupported_format" },
  { name: "Empty hall", duration_s: 5.8 },
  { name: "Vintage wooden broadcast booth with acoustic foam panels", duration_s: 0.7 },
  { name: "Subway tunnel", duration_s: 4.1 },
];

const fail = (code: string, message = code): ServiceError => ({ code, message });

function slugifyStem(name: string): string {
  const slug = name
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "_")
    .replace(/^_+|_+$/g, "");
  return slug || DEFAULT_IR_ID_BASE;
}

function truncatePrefix(base: string, maxLen: number): string {
  return base.slice(0, maxLen).replace(/_+$/, "");
}

export class ImpulseResponseMock {
  #items: ImpulseResponseInfo[] = INITIAL_ITEMS.map((item) => ({ ...item }));
  #nextPick = 0;
  #onRemove?: (id: string) => void;

  constructor(options: ImpulseResponseMockOptions = {}) {
    this.#onRemove = options.onRemove;
  }

  commands(): Record<string, (args: Args) => unknown> {
    return {
      ir_list: () => this.#items.map((item) => ({ ...item })),
      ir_add: () => this.#add(),
      ir_replace: (args) => this.#replace(String(args.id)),
      ir_remove: (args) => this.#remove(String(args.id)),
    };
  }

  #nextFakePick(): { name: string; duration_s: number } {
    const index = this.#nextPick;
    this.#nextPick += 1;
    const pick = FAKE_PICKS[index % FAKE_PICKS.length];
    if (pick.error) throw fail(pick.error);
    const cycle = Math.floor(index / FAKE_PICKS.length);
    const name = cycle > 0 ? `${pick.name} ${cycle + 1}` : pick.name;
    return { name, duration_s: pick.duration_s };
  }

  #uniqueId(name: string): string {
    const base = slugifyStem(name);
    const isTaken = (candidate: string) =>
      candidate === NO_IR_ID || this.#items.some((item) => item.id === candidate);
    const first = truncatePrefix(base, MAX_IR_ID_CHARS);
    if (first && !isTaken(first)) return first;
    for (let suffixNum = 2; ; suffixNum += 1) {
      const suffix = `_${suffixNum}`;
      const prefix = truncatePrefix(base, Math.max(0, MAX_IR_ID_CHARS - suffix.length)) || DEFAULT_IR_ID_BASE;
      const candidate = `${prefix}${suffix}`;
      if (!isTaken(candidate)) return candidate;
    }
  }

  #add(): ImpulseResponseInfo {
    const pick = this.#nextFakePick();
    const info: ImpulseResponseInfo = {
      id: this.#uniqueId(pick.name),
      name: pick.name,
      duration_s: pick.duration_s,
      status: "ready",
    };
    this.#items.push(info);
    return info;
  }

  #replace(id: string): ImpulseResponseInfo {
    const index = this.#items.findIndex((item) => item.id === id);
    if (index === -1) throw fail("audio.ir_not_found", id);
    const pick = this.#nextFakePick();
    const updated: ImpulseResponseInfo = {
      id,
      name: pick.name,
      duration_s: pick.duration_s,
      status: "ready",
    };
    this.#items[index] = updated;
    return updated;
  }

  #remove(id: string): void {
    const index = this.#items.findIndex((item) => item.id === id);
    if (index === -1) throw fail("audio.ir_not_found", id);
    this.#items.splice(index, 1);
    this.#onRemove?.(id);
  }
}
