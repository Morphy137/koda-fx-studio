// Operations of the soundboard screen: adding files (dialog or drop), removing a sound after a
// confirmation, and the context menu of a pad.
import { errorLabel, soundboard, type SoundInfo } from "$lib/audio";
import { t } from "$lib/i18n/index.svelte";
import { confirmDialog, toast, type MenuItem } from "$lib/ui";
import { appearanceDialog } from "../cards/appearance-dialog.svelte";
import { soundEditor } from "./sound-editor.svelte";
import { moveSound, neighbourIndex } from "./sound-order";
import { isPressable, modeLabel } from "./sound-visuals";

/** Refused files that get a toast each; the rest are summarised in one more. */
const MAX_REJECTION_TOASTS = 3;

function fileName(path: string): string {
  return path.split(/[\\/]/).pop() ?? path;
}

/** Adds files by path and tells the user about every one the backend refused. */
export async function addSoundPaths(paths: string[]): Promise<void> {
  const outcome = await soundboard.add(paths);
  if (!outcome) return;
  outcome.rejected.slice(0, MAX_REJECTION_TOASTS).forEach((file) => {
    toast.danger(
      t("soundboard.add_result.rejected", {
        name: fileName(file.path),
        reason: errorLabel({ code: file.code, message: file.message }),
      }),
    );
  });
  const hidden = outcome.rejected.length - MAX_REJECTION_TOASTS;
  if (hidden > 0) toast.danger(t("soundboard.add_result.rejected_more", { count: hidden }));
}

/** Opens the file dialog and adds what was chosen. */
export async function addSoundsFromDialog(): Promise<void> {
  await addSoundPaths(await soundboard.pickFiles());
}

export async function removeSound(sound: SoundInfo): Promise<boolean> {
  const confirmed = await confirmDialog({
    title: t("soundboard.remove.title", { name: sound.name }),
    message: t("soundboard.remove.message"),
    confirmLabel: t("soundboard.remove.confirm"),
    cancelLabel: t("common.cancel"),
    danger: true,
  });
  if (!confirmed || !(await soundboard.remove(sound.id))) return false;
  if (soundEditor.id === sound.id) soundEditor.close();
  toast.ok(t("soundboard.remove.done", { name: sound.name }));
  return true;
}

export function isPlaying(id: string): boolean {
  return soundboard.playback.has(id);
}

/** What pressing a pad does: nothing while the file is not usable, otherwise start or stop by mode. */
export function pressPad(sound: SoundInfo): void {
  if (!isPressable(sound)) return;
  void soundboard.trigger(sound.id);
}

/** Context menu of a pad; moving is inside the pad's group (favourites or the rest). */
export function padMenuItems(sound: SoundInfo): MenuItem[] {
  const playing = isPlaying(sound.id) || sound.state === "preparing";
  const ready = isPressable(sound);
  return [
    {
      id: "play",
      label: playing ? t("soundboard.menu.stop") : t("soundboard.menu.play"),
      icon: playing ? "stop" : "play",
      disabled: !ready,
      onselect: () => void (playing ? soundboard.stop(sound.id) : soundboard.trigger(sound.id)),
    },
    { kind: "separator" },
    {
      id: "edit",
      label: t("soundboard.menu.edit"),
      icon: "sliders",
      onselect: () => soundEditor.show(sound.id),
    },
    {
      id: "rename",
      label: t("soundboard.menu.rename"),
      icon: "pencil",
      onselect: () => soundEditor.show(sound.id, "name"),
    },
    {
      id: "appearance",
      label: t("cards.edit.menu"),
      icon: "palette",
      onselect: () => appearanceDialog.show({ kind: "sound", sound }),
    },
    {
      id: "move-earlier",
      label: t("soundboard.menu.move_earlier"),
      icon: "arrow-left",
      disabled: neighbourIndex(sound.id, -1) < 0,
      onselect: () => void moveSound(sound.id, -1),
    },
    {
      id: "move-later",
      label: t("soundboard.menu.move_later"),
      icon: "arrow-right",
      disabled: neighbourIndex(sound.id, 1) < 0,
      onselect: () => void moveSound(sound.id, 1),
    },
    ...(sound.state === "unavailable"
      ? [
          {
            id: "reload",
            label: t("soundboard.menu.reload"),
            icon: "refresh",
            onselect: () => void soundboard.reload(sound.id),
          } satisfies MenuItem,
        ]
      : []),
    { kind: "separator" },
    {
      id: "remove",
      label: t("soundboard.menu.remove"),
      icon: "trash",
      danger: true,
      onselect: () => void removeSound(sound),
    },
  ];
}

/** Pad label for assistive technology: name and what pressing does. */
export function padLabel(sound: SoundInfo): string {
  return t("soundboard.pad.label", { name: sound.name, mode: modeLabel(sound.mode) });
}
