// Isolated UI mock: metadata and simulated indicators only. No files are read and no audio plays.
export interface MockSound {
  id: string;
  name: string;
  volume: number;
  start: number;
  end: number | null;
  loop: boolean;
  shortcut: string;
}

export type SoundChanges = Partial<Pick<MockSound, "volume" | "start" | "end" | "loop" | "shortcut">>;

export function createSoundboardMock() {
  let entries: MockSound[] = [];
  let active: string[] = [];
  let nextId = 0;

  function find(id: string): MockSound {
    const sound = entries.find((entry) => entry.id === id);
    if (!sound) throw new Error("Unknown sound");
    return sound;
  }

  return {
    sounds: () => entries.map((entry) => ({ ...entry })),
    playing: () => [...active],
    add(name: string): MockSound {
      if (!/\.(wav|mp3|ogg|flac)$/i.test(name)) throw new Error("Unsupported file");
      const sound: MockSound = { id: String(++nextId), name, volume: 1, start: 0, end: null, loop: false, shortcut: "" };
      entries = [...entries, sound];
      return { ...sound };
    },
    update(id: string, changes: SoundChanges): void {
      const sound = { ...find(id), ...changes };
      if (!Number.isFinite(sound.start) || sound.start < 0 ||
          (sound.end !== null && (!Number.isFinite(sound.end) || sound.end <= sound.start)) ||
          !Number.isFinite(sound.volume) || sound.volume < 0 || sound.volume > 1) {
        throw new Error("Invalid sound settings");
      }
      entries = entries.map((entry) => entry.id === id ? sound : entry);
    },
    trigger(id: string): void {
      find(id);
      if (!active.includes(id)) active = [...active, id];
    },
    stop(id: string): void {
      find(id);
      active = active.filter((item) => item !== id);
    },
    remove(id: string): void {
      find(id);
      entries = entries.filter((item) => item.id !== id);
      active = active.filter((item) => item !== id);
    },
  };
}
