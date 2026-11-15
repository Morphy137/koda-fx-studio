// Soundboard store: the sound library, the soundboard mix and which sounds play right now.
//
// Reading: `soundboard.sounds` (library order), `soundboard.find(id)`, `soundboard.mix`. Playback
// arrives ~30 times per second while something plays, as a map replaced as a whole; a pad reads
// its own entry in a `$derived` (`soundboard.playback.get(id)`), which only notifies the pad when
// the entry's primitives change. Operations that need the caller to show a field error (`rename`,
// `setTrim`, `setShortcut`) return a `Result`; the others report failures as a toast.
import {
  onSoundboardLibrary,
  onSoundboardPlayback,
  onSoundboardSound,
  soundboardApi,
} from "./api";
import type { UnlistenFn } from "./backend";
import { t } from "$lib/i18n/index.svelte";
import { toast } from "$lib/ui/toast/toast.svelte";
import { attempt, guarded, reportError, type Result } from "./errors";
import { createThrottle, SLIDER_SEND_INTERVAL_MS } from "./throttle";
import type {
  AddOutcome,
  PlaybackInfo,
  ServiceError,
  SoundColour,
  SoundInfo,
  SoundMode,
  SoundShortcutOutcome,
  SoundboardMix,
} from "./types";

const DEFAULT_MIX: SoundboardMix = {
  cable_volume: 1,
  monitor_volume: 1,
  monitor_enabled: true,
  duck_enabled: false,
  duck_depth_db: 12,
};

export class SoundboardStore {
  /** The library, in the order the pads are shown. */
  sounds = $state.raw<SoundInfo[]>([]);
  mix = $state.raw<SoundboardMix>({ ...DEFAULT_MIX });
  /** Sounds playing now, by id. */
  playback = $state.raw<ReadonlyMap<string, PlaybackInfo>>(new Map());
  /** True once the library has been read. */
  loaded = $state(false);
  /** Why the library could not be read; null when it could. */
  loadError = $state.raw<ServiceError | null>(null);

  anyPlaying = $derived(this.playback.size > 0);

  #unlisteners: UnlistenFn[] = [];
  #disposed = false;
  /** Sounds added in this session whose first analysis has not finished yet. */
  #awaitingLongNotice = new Set<string>();
  #volumeThrottles = new Map<string, (volume: number) => void>();
  #sendMix = createThrottle(
    (mix: SoundboardMix) => guarded(() => soundboardApi.mixSet(mix)),
    SLIDER_SEND_INTERVAL_MS,
  );

  /** Subscribes to the soundboard events and reads the current state. */
  async init(): Promise<void> {
    this.#disposed = false;
    const listeners = await Promise.all([
      onSoundboardLibrary((sounds) => (this.sounds = sounds)),
      onSoundboardSound((sound) => this.#acceptSound(sound)),
      onSoundboardPlayback((state) => this.#acceptPlayback(state.playing)),
    ]);
    if (this.#disposed) {
      listeners.forEach((unlisten) => unlisten());
      return;
    }
    this.#unlisteners = listeners;
    await this.refresh();
  }

  dispose(): void {
    this.#disposed = true;
    this.#unlisteners.forEach((unlisten) => unlisten());
    this.#unlisteners = [];
  }

  /** Reads the library, the mix and the playback again. */
  async refresh(): Promise<void> {
    const [sounds, mix, playback] = await Promise.all([
      attempt(() => soundboardApi.list()),
      attempt(() => soundboardApi.mixGet()),
      attempt(() => soundboardApi.playback()),
    ]);
    if (sounds.ok) {
      this.sounds = sounds.value;
      this.loadError = null;
    } else {
      this.loadError = sounds.error;
    }
    if (mix.ok) this.mix = mix.value;
    if (playback.ok) this.#acceptPlayback(playback.value.playing);
    this.loaded = true;
  }

  find(id: string): SoundInfo | undefined {
    return this.sounds.find((sound) => sound.id === id);
  }

  /** Opens the native file dialog; the paths to pass to `add` (empty when cancelled). */
  async pickFiles(): Promise<string[]> {
    return (await guarded(() => soundboardApi.pickFiles())) ?? [];
  }

  /** Adds files by path. The new sounds arrive `loading`; refused paths come back in `rejected`. */
  async add(paths: string[]): Promise<AddOutcome | undefined> {
    if (paths.length === 0) return undefined;
    const outcome = await guarded(() => soundboardApi.add(paths));
    if (!outcome) return undefined;
    // The library event normally lands first; this covers the other order.
    const known = new Set(this.sounds.map((sound) => sound.id));
    const fresh = outcome.added.filter((sound) => !known.has(sound.id));
    if (fresh.length > 0) this.sounds = [...this.sounds, ...fresh];
    outcome.added.forEach((sound) => this.#awaitingLongNotice.add(sound.id));
    outcome.added.forEach((sound) => this.#noticeLong(this.find(sound.id) ?? sound));
    return outcome;
  }

  async remove(id: string): Promise<boolean> {
    const result = await attempt(() => soundboardApi.remove(id));
    if (!result.ok) {
      reportError(result.error);
      return false;
    }
    this.sounds = this.sounds.filter((sound) => sound.id !== id);
    this.#volumeThrottles.delete(id);
    return true;
  }

  async rename(id: string, name: string): Promise<Result<SoundInfo>> {
    const result = await attempt(() => soundboardApi.rename(id, name));
    if (result.ok) this.#acceptSound(result.value);
    return result;
  }

  /** Shows the order of `ids` at once and tells the backend; a refusal restores the library. */
  async reorder(ids: string[]): Promise<void> {
    const previous = this.sounds;
    const byId = new Map(previous.map((sound) => [sound.id, sound]));
    this.sounds = ids.flatMap((id) => byId.get(id) ?? []);
    const result = await attempt(() => soundboardApi.reorder(ids));
    if (result.ok) {
      this.sounds = result.value;
      return;
    }
    reportError(result.error);
    this.sounds = previous;
  }

  /** Moves a sound `offset` places (negative is earlier); stays put at either end. */
  async move(id: string, offset: number): Promise<void> {
    const ids = this.sounds.map((sound) => sound.id);
    const from = ids.indexOf(id);
    const to = from + offset;
    if (from < 0 || to < 0 || to >= ids.length) return;
    ids.splice(to, 0, ...ids.splice(from, 1));
    await this.reorder(ids);
  }

  /** Throttled while a slider is dragged; the backend echoes the sound back as an event. */
  setVolume(id: string, volume: number): void {
    let send = this.#volumeThrottles.get(id);
    if (!send) {
      send = createThrottle(
        (value: number) => guarded(() => soundboardApi.setVolume(id, value)),
        SLIDER_SEND_INTERVAL_MS,
      );
      this.#volumeThrottles.set(id, send);
    }
    send(volume);
  }

  async setTrim(id: string, startMs: number, endMs: number | null): Promise<Result<SoundInfo>> {
    const result = await attempt(() => soundboardApi.setTrim(id, startMs, endMs));
    if (result.ok) this.#acceptSound(result.value);
    return result;
  }

  async setMode(id: string, mode: SoundMode): Promise<void> {
    const sound = await guarded(() => soundboardApi.setMode(id, mode));
    if (sound) this.#acceptSound(sound);
  }

  async setColour(id: string, colour: SoundColour): Promise<void> {
    const sound = await guarded(() => soundboardApi.setColour(id, colour));
    if (sound) this.#acceptSound(sound);
  }

  async setShortcut(id: string, shortcut: string | null): Promise<Result<SoundShortcutOutcome>> {
    const result = await attempt(() => soundboardApi.setShortcut(id, shortcut));
    if (result.ok) this.#acceptSound(result.value.sound);
    return result;
  }

  async reload(id: string): Promise<void> {
    const sound = await guarded(() => soundboardApi.reload(id));
    if (sound) this.#acceptSound(sound);
  }

  trigger(id: string): Promise<unknown> {
    return guarded(() => soundboardApi.trigger(id));
  }

  stop(id: string): Promise<unknown> {
    return guarded(() => soundboardApi.stop(id));
  }

  stopAll(): Promise<unknown> {
    return guarded(() => soundboardApi.stopAll());
  }

  /** Changes part of the mix at once and sends it (throttled while a slider is dragged). */
  setMix(patch: Partial<SoundboardMix>): void {
    this.mix = { ...this.mix, ...patch };
    this.#sendMix(this.mix);
  }

  #acceptSound(sound: SoundInfo): void {
    if (!this.sounds.some((entry) => entry.id === sound.id)) return;
    this.sounds = this.sounds.map((entry) => (entry.id === sound.id ? sound : entry));
    this.#noticeLong(sound);
  }

  /** A long sound that was just added gets a one-time, non-blocking notice, not an error. */
  #noticeLong(sound: SoundInfo): void {
    if (!this.#awaitingLongNotice.has(sound.id) || sound.state === "loading") return;
    this.#awaitingLongNotice.delete(sound.id);
    if (sound.long) toast.info(t("soundboard.add_result.long", { name: sound.name }));
  }

  #acceptPlayback(playing: PlaybackInfo[]): void {
    if (playing.length === 0 && this.playback.size === 0) return;
    this.playback = new Map(playing.map((info) => [info.id, info]));
  }
}

export const soundboard = new SoundboardStore();
