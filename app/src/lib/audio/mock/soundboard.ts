// Simulated soundboard for the browser mock: the same commands and events as `soundboard.rs`.
// Nothing is read from disk and nothing is heard. Files "load" after a short delay with a
// generated overview, playback progress is emitted at ~30 Hz while something plays, and the three
// modes behave like the real player. File names pick the outcome: a name with "missing" loads as
// unavailable (the first reload still fails, the second succeeds), "toolong" fails as too long, and
// a name with "long" yields a long sound (over 60 s): it is analysed once and then `on_demand`;
// pressing it is `preparing` for a moment, then plays; after a while unused it is released again.
import type {
  AddOutcome,
  PlaybackInfo,
  PlaybackState,
  ServiceError,
  SoundColour,
  SoundInfo,
  SoundMode,
  SoundShortcutOutcome,
  SoundboardMix,
} from "../types";
import { MAX_DUCK_DEPTH_DB, MAX_SOUND_NAME_CHARS, MAX_SOUND_VOLUME, SOUND_COLOURS, SOUND_MODES } from "../types";

type Args = Record<string, unknown>;

export interface SoundboardMockHost {
  emit(event: string, payload: unknown): void;
  isEngineRunning(): boolean;
  /** Canonical, validated form of a binding; throws a `ServiceError` for an invalid one. */
  normaliseBinding(binding: string): string;
  /** Whether another action (not a sound) already uses this binding. */
  isActionBinding(binding: string): boolean;
}

const SUPPORTED_EXTENSIONS = new Set(["wav", "mp3", "ogg", "flac"]);
const FAKE_PICKS = [
  "C:\\Sounds\\airhorn.wav",
  "C:\\Sounds\\applause.mp3",
  "C:\\Sounds\\rimshot.ogg",
  "C:\\Sounds\\sad-trombone.flac",
  "C:\\Sounds\\missing-intro.wav",
  "C:\\Sounds\\notes.txt",
  "C:\\Sounds\\drumroll.wav",
  "C:\\Sounds\\crickets.mp3",
  "C:\\Sounds\\long-podcast-intro.mp3",
];
const PICKS_PER_CALL = 3;
const LOAD_DELAY_MS = 700;
const LOAD_STAGGER_MS = 250;
const PLAYBACK_TICK_MS = 33;
const OVERVIEW_POINTS = 200;
const MIN_DURATION_MS = 900;
const DURATION_SPREAD_MS = 9_000;
const SHORTCUT_REFUSED_PREFIX = "super+";
const LONG_MIN_DURATION_MS = 61_000;
const LONG_DURATION_SPREAD_MS = 240_000;
const PREPARE_DELAY_MS = 1_500;
/** The real backend waits 10 minutes; the mock is short enough to watch the release happen. */
const IDLE_RELEASE_MS = 30_000;

const fail = (code: string, message = code): ServiceError => ({ code, message });

interface Entry {
  info: SoundInfo;
  /** Reloads attempted on a "missing" file. */
  reloads: number;
  /** Pending end of a `preparing` state. */
  prepare?: ReturnType<typeof setTimeout>;
  /** Pending release of a loaded long sound. */
  release?: ReturnType<typeof setTimeout>;
}

interface Voice {
  /** Milliseconds played since the trim start. */
  position: number;
}

function hash(text: string): number {
  let value = 2166136261;
  for (let index = 0; index < text.length; index += 1) {
    value = Math.imul(value ^ text.charCodeAt(index), 16777619);
  }
  return value >>> 0;
}

/** Small deterministic generator, so a file always gets the same fake waveform. */
function random(seed: number): () => number {
  let state = seed;
  return () => {
    state = (state + 0x6d2b79f5) | 0;
    let mixed = Math.imul(state ^ (state >>> 15), 1 | state);
    mixed = (mixed + Math.imul(mixed ^ (mixed >>> 7), 61 | mixed)) ^ mixed;
    return ((mixed ^ (mixed >>> 14)) >>> 0) / 4294967296;
  };
}

function fakeOverview(seed: number): number[] {
  const next = random(seed);
  const bumps = Array.from({ length: 4 }, () => ({ at: next(), width: 0.06 + next() * 0.18, height: 0.4 + next() * 0.6 }));
  return Array.from({ length: OVERVIEW_POINTS }, (_, index) => {
    const x = index / (OVERVIEW_POINTS - 1);
    const envelope = Math.max(0.05, ...bumps.map((bump) => bump.height * Math.exp(-(((x - bump.at) / bump.width) ** 2))));
    return Math.min(1, envelope * (0.55 + 0.45 * next()));
  });
}

function baseName(path: string): string {
  const file = path.split(/[\\/]/).pop() ?? path;
  const dot = file.lastIndexOf(".");
  return dot > 0 ? file.slice(0, dot) : file;
}

function extension(path: string): string {
  const dot = path.lastIndexOf(".");
  return dot < 0 ? "" : path.slice(dot + 1).toLowerCase();
}

export class SoundboardMock {
  #entries: Entry[] = [];
  #voices = new Map<string, Voice>();
  #mix: SoundboardMix = {
    cable_volume: 1,
    monitor_volume: 1,
    monitor_enabled: true,
    duck_enabled: false,
    duck_depth_db: 12,
  };
  #warnings: Record<string, string> = {};
  #nextId = 1;
  #nextPick = 0;
  #timer: ReturnType<typeof setInterval> | undefined;
  #lastTick = 0;
  readonly #host: SoundboardMockHost;

  constructor(host: SoundboardMockHost) {
    this.#host = host;
  }

  /** `sound:<id>` registration warnings, merged into `shortcuts_get`. */
  shortcutWarnings(): Record<string, string> {
    return { ...this.#warnings };
  }

  commands(): Record<string, (args: Args) => unknown> {
    return {
      soundboard_list: () => this.#list(),
      soundboard_pick_files: () => this.#pickFiles(),
      soundboard_add: (args) => this.#add(args.paths as string[]),
      soundboard_remove: (args) => this.#remove(String(args.id)),
      soundboard_rename: (args) => this.#rename(String(args.id), String(args.name)),
      soundboard_reorder: (args) => this.#reorder(args.ids as string[]),
      soundboard_set_volume: (args) => this.#setVolume(String(args.id), Number(args.volume)),
      soundboard_set_trim: (args) =>
        this.#setTrim(String(args.id), Number(args.startMs), args.endMs === null ? null : Number(args.endMs)),
      soundboard_set_mode: (args) => this.#setMode(String(args.id), args.mode as SoundMode),
      soundboard_set_colour: (args) => this.#setColour(String(args.id), String(args.colour)),
      soundboard_set_shortcut: (args) =>
        this.#setShortcut(String(args.id), args.shortcut === null ? null : String(args.shortcut)),
      soundboard_reload: (args) => this.#reload(String(args.id)),
      soundboard_trigger: (args) => this.#trigger(String(args.id)),
      soundboard_toggle: (args) => this.#toggle(String(args.id)),
      soundboard_stop: (args) => this.#stop(String(args.id)),
      soundboard_stop_all: () => this.#stopAll(),
      soundboard_playback: () => this.#playbackState(),
      soundboard_mix_get: () => this.#mix,
      soundboard_mix_set: (args) => this.#setMix(args.mix as SoundboardMix),
    };
  }

  /* ---------------------------------------- library ---------------------------------------- */

  #list(): SoundInfo[] {
    return this.#entries.map((entry) => entry.info);
  }

  #entry(id: string): Entry {
    const entry = this.#entries.find((candidate) => candidate.info.id === id);
    if (!entry) throw fail("audio.sound_not_found", id);
    return entry;
  }

  #update(id: string, patch: Partial<SoundInfo>): SoundInfo {
    const entry = this.#entry(id);
    entry.info = { ...entry.info, ...patch };
    this.#host.emit("soundboard://sound", entry.info);
    return entry.info;
  }

  #pickFiles(): string[] {
    const picks = Array.from(
      { length: PICKS_PER_CALL },
      (_, offset) => FAKE_PICKS[(this.#nextPick + offset) % FAKE_PICKS.length],
    );
    this.#nextPick = (this.#nextPick + PICKS_PER_CALL) % FAKE_PICKS.length;
    return picks;
  }

  #add(paths: string[]): AddOutcome {
    const added: SoundInfo[] = [];
    const rejected: AddOutcome["rejected"] = [];
    paths.forEach((path) => {
      if (!SUPPORTED_EXTENSIONS.has(extension(path))) {
        rejected.push({ path, code: "audio.sound_unsupported_format", message: path });
        return;
      }
      const id = `snd-${this.#nextId}`;
      const colour = SOUND_COLOURS[this.#nextId % SOUND_COLOURS.length];
      this.#nextId += 1;
      const info: SoundInfo = {
        id,
        name: baseName(path).slice(0, MAX_SOUND_NAME_CHARS),
        path,
        state: "loading",
        long: false,
        error: null,
        duration_ms: null,
        volume: 1,
        trim_start_ms: 0,
        trim_end_ms: null,
        mode: "one_shot",
        colour,
        shortcut: null,
        overview: [],
      };
      this.#entries.push({ info, reloads: 0 });
      added.push(info);
      this.#finishLoading(id, LOAD_DELAY_MS + added.length * LOAD_STAGGER_MS);
    });
    if (added.length > 0) this.#host.emit("soundboard://library", this.#list());
    return { added, rejected };
  }

  /** Decodes after a delay: the file name decides whether it works. */
  #finishLoading(id: string, delayMs: number): void {
    setTimeout(() => {
      const entry = this.#entries.find((candidate) => candidate.info.id === id);
      if (!entry) return;
      const { path } = entry.info;
      if (path.includes("missing") && entry.reloads < 2) {
        this.#update(id, { state: "unavailable", error: "audio.sound_file_missing" });
      } else if (path.includes("toolong")) {
        this.#update(id, { state: "unavailable", error: "audio.sound_too_long" });
      } else if (path.includes("long")) {
        const seed = hash(path);
        this.#clearTimers(entry);
        this.#update(id, {
          state: "on_demand",
          long: true,
          error: null,
          duration_ms: LONG_MIN_DURATION_MS + (seed % LONG_DURATION_SPREAD_MS),
          overview: fakeOverview(seed),
        });
      } else {
        const seed = hash(path);
        this.#update(id, {
          long: false,
          state: "ready",
          error: null,
          duration_ms: MIN_DURATION_MS + (seed % DURATION_SPREAD_MS),
          overview: fakeOverview(seed),
        });
      }
    }, delayMs);
  }

  #clearTimers(entry: Entry): void {
    clearTimeout(entry.prepare);
    clearTimeout(entry.release);
    entry.prepare = undefined;
    entry.release = undefined;
  }

  #remove(id: string): null {
    this.#clearTimers(this.#entry(id));
    this.#entries = this.#entries.filter((entry) => entry.info.id !== id);
    this.#voices.delete(id);
    if (this.#warnings[`sound:${id}`] !== undefined) delete this.#warnings[`sound:${id}`];
    this.#host.emit("soundboard://library", this.#list());
    this.#publishPlayback();
    return null;
  }

  #rename(id: string, name: string): SoundInfo {
    const trimmed = name.trim().slice(0, MAX_SOUND_NAME_CHARS);
    if (!trimmed) throw fail("audio.invalid_sound_settings", "the name is empty");
    return this.#update(id, { name: trimmed });
  }

  #reorder(ids: string[]): SoundInfo[] {
    const known = new Set(this.#entries.map((entry) => entry.info.id));
    if (ids.length !== known.size || new Set(ids).size !== ids.length || ids.some((id) => !known.has(id))) {
      throw fail("audio.invalid_sound_order");
    }
    this.#entries = ids.map((id) => this.#entry(id));
    this.#host.emit("soundboard://library", this.#list());
    return this.#list();
  }

  #setVolume(id: string, volume: number): SoundInfo {
    if (!Number.isFinite(volume)) throw fail("audio.invalid_sound_settings", "the volume is not a number");
    return this.#update(id, { volume: Math.min(MAX_SOUND_VOLUME, Math.max(0, volume)) });
  }

  #setTrim(id: string, startMs: number, endMs: number | null): SoundInfo {
    const entry = this.#entry(id);
    if (endMs !== null && endMs <= startMs) {
      throw fail("audio.invalid_sound_settings", "the trim end must come after the trim start");
    }
    const duration = entry.info.duration_ms;
    if (duration !== null && startMs >= duration) {
      throw fail("audio.invalid_sound_settings", "the trim start is past the end of the sound");
    }
    const end = duration !== null && endMs !== null && endMs >= duration ? null : endMs;
    return this.#update(id, { trim_start_ms: startMs, trim_end_ms: end });
  }

  #setMode(id: string, mode: SoundMode): SoundInfo {
    if (!SOUND_MODES.includes(mode)) throw fail("audio.invalid_sound_settings", "unknown mode");
    return this.#update(id, { mode });
  }

  #setColour(id: string, colour: string): SoundInfo {
    if (!SOUND_COLOURS.includes(colour as SoundColour)) throw fail("audio.invalid_sound_settings", "unknown colour");
    return this.#update(id, { colour });
  }

  #setShortcut(id: string, shortcut: string | null): SoundShortcutOutcome {
    this.#entry(id);
    const warningKey = `sound:${id}`;
    let binding: string | null = null;
    if (shortcut !== null) {
      binding = this.#host.normaliseBinding(shortcut);
      const canonical = binding.toLowerCase();
      const clashes = this.#entries.some(
        (entry) => entry.info.id !== id && entry.info.shortcut?.toLowerCase() === canonical,
      );
      if (clashes || this.#host.isActionBinding(binding)) throw fail("audio.shortcut_conflict", binding);
    }
    const sound = this.#update(id, { shortcut: binding });
    const warning = binding?.toLowerCase().startsWith(SHORTCUT_REFUSED_PREFIX)
      ? "The operating system refused this shortcut: it is reserved."
      : null;
    if (warning) this.#warnings[warningKey] = warning;
    else delete this.#warnings[warningKey];
    return { sound, warning };
  }

  #reload(id: string): SoundInfo {
    const entry = this.#entry(id);
    entry.reloads += 1;
    this.#clearTimers(entry);
    this.#voices.delete(id);
    const sound = this.#update(id, { state: "loading", error: null });
    this.#finishLoading(id, LOAD_DELAY_MS);
    return sound;
  }

  /* --------------------------------------- playback --------------------------------------- */

  /**
   * The entry a press acts on, or null when the press was already handled: a long sound that is
   * not in memory starts preparing, and one that is preparing is cancelled.
   */
  #playable(id: string): Entry | null {
    const entry = this.#entry(id);
    if (!this.#host.isEngineRunning()) throw fail("audio.not_running");
    const { state } = entry.info;
    if (state === "preparing") {
      this.#cancelPrepare(entry);
      return null;
    }
    if (state === "on_demand") {
      this.#prepare(entry);
      return null;
    }
    if (state !== "ready") throw fail("audio.sound_not_ready", id);
    return entry;
  }

  #prepare(entry: Entry): void {
    const { id } = entry.info;
    this.#update(id, { state: "preparing" });
    entry.prepare = setTimeout(() => {
      entry.prepare = undefined;
      if (entry.info.state !== "preparing") return;
      this.#update(id, { state: "ready" });
      this.#voices.set(id, { position: 0 });
      this.#afterVoicesChanged();
    }, PREPARE_DELAY_MS);
  }

  #cancelPrepare(entry: Entry): void {
    clearTimeout(entry.prepare);
    entry.prepare = undefined;
    if (entry.info.state === "preparing") this.#update(entry.info.id, { state: "on_demand" });
  }

  /** A loaded long sound is released after the idle period; playing it holds the release back. */
  #syncReleaseTimers(): void {
    this.#entries.forEach((entry) => {
      const { id, long, state } = entry.info;
      if (!long || state !== "ready" || this.#voices.has(id)) {
        clearTimeout(entry.release);
        entry.release = undefined;
        return;
      }
      if (entry.release !== undefined) return;
      entry.release = setTimeout(() => {
        entry.release = undefined;
        if (entry.info.state === "ready" && !this.#voices.has(id)) this.#update(id, { state: "on_demand" });
      }, IDLE_RELEASE_MS);
    });
  }

  #trigger(id: string): null {
    const entry = this.#playable(id);
    if (!entry) return null;
    if (entry.info.mode === "toggle" && this.#voices.has(id)) this.#voices.delete(id);
    else this.#voices.set(id, { position: 0 });
    this.#afterVoicesChanged();
    return null;
  }

  #toggle(id: string): null {
    if (!this.#playable(id)) return null;
    if (this.#voices.has(id)) this.#voices.delete(id);
    else this.#voices.set(id, { position: 0 });
    this.#afterVoicesChanged();
    return null;
  }

  #stop(id: string): null {
    const entry = this.#entry(id);
    this.#cancelPrepare(entry);
    this.#voices.delete(id);
    this.#afterVoicesChanged();
    return null;
  }

  #stopAll(): null {
    this.#entries.forEach((entry) => this.#cancelPrepare(entry));
    this.#voices.clear();
    this.#afterVoicesChanged();
    return null;
  }

  #lengthMs(info: SoundInfo): number {
    const end = info.trim_end_ms ?? info.duration_ms ?? 0;
    return Math.max(1, end - info.trim_start_ms);
  }

  #playbackState(): PlaybackState {
    const playing: PlaybackInfo[] = [];
    this.#voices.forEach((voice, id) => {
      const entry = this.#entries.find((candidate) => candidate.info.id === id);
      if (!entry) return;
      const length = this.#lengthMs(entry.info);
      playing.push({ id, position_ms: Math.min(length, Math.round(voice.position)), length_ms: length });
    });
    return { playing };
  }

  #publishPlayback(): void {
    this.#host.emit("soundboard://playback", this.#playbackState());
  }

  #afterVoicesChanged(): void {
    this.#syncReleaseTimers();
    this.#publishPlayback();
    if (this.#voices.size > 0 && this.#timer === undefined) {
      this.#lastTick = performance.now();
      this.#timer = setInterval(() => this.#tick(), PLAYBACK_TICK_MS);
    }
  }

  #tick(): void {
    const now = performance.now();
    const elapsed = now - this.#lastTick;
    this.#lastTick = now;
    this.#voices.forEach((voice, id) => {
      const entry = this.#entries.find((candidate) => candidate.info.id === id);
      if (!entry) {
        this.#voices.delete(id);
        return;
      }
      const length = this.#lengthMs(entry.info);
      voice.position += elapsed;
      if (voice.position < length) return;
      if (entry.info.mode === "loop") voice.position %= length;
      else this.#voices.delete(id);
    });
    this.#syncReleaseTimers();
    this.#publishPlayback();
    if (this.#voices.size === 0) {
      clearInterval(this.#timer);
      this.#timer = undefined;
    }
  }

  /* ------------------------------------------ mix ------------------------------------------ */

  #setMix(mix: SoundboardMix): SoundboardMix {
    const volume = (value: number) => Math.min(MAX_SOUND_VOLUME, Math.max(0, Number.isFinite(value) ? value : 1));
    this.#mix = {
      cable_volume: volume(mix.cable_volume),
      monitor_volume: volume(mix.monitor_volume),
      monitor_enabled: Boolean(mix.monitor_enabled),
      duck_enabled: Boolean(mix.duck_enabled),
      duck_depth_db: Math.min(MAX_DUCK_DEPTH_DB, Math.max(0, Number.isFinite(mix.duck_depth_db) ? mix.duck_depth_db : 0)),
    };
    return this.#mix;
  }
}
