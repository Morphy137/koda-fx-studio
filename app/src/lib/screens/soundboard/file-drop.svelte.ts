// Files dropped on the window. In the desktop app the webview reports the dragged files' paths
// as `tauri://drag-*` events; in a plain browser (development with the mock backend) the DOM
// drag events stand in, and a dropped file becomes a fake path built from its name.
import { backendMode, listen, type UnlistenFn } from "$lib/audio/backend";

const DRAG_ENTER = "tauri://drag-enter";
const DRAG_DROP = "tauri://drag-drop";
const DRAG_LEAVE = "tauri://drag-leave";
const MOCK_DROP_FOLDER = "C:\\Dropped\\";
const FILES_TYPE = "Files";

interface DragPayload {
  paths: string[];
}

class FileDropState {
  /** True while files are dragged over the window. */
  hovering = $state(false);
}

export const fileDrop = new FileDropState();

function watchTauri(onDrop: (paths: string[]) => void): () => void {
  let disposed = false;
  const unlisteners: UnlistenFn[] = [];
  void Promise.all([
    listen<DragPayload>(DRAG_ENTER, () => (fileDrop.hovering = true)),
    listen<DragPayload>(DRAG_LEAVE, () => (fileDrop.hovering = false)),
    listen<DragPayload>(DRAG_DROP, (payload) => {
      fileDrop.hovering = false;
      if (payload.paths.length > 0) onDrop(payload.paths);
    }),
  ]).then((listeners) => {
    if (disposed) listeners.forEach((unlisten) => unlisten());
    else unlisteners.push(...listeners);
  });
  return () => {
    disposed = true;
    unlisteners.forEach((unlisten) => unlisten());
    fileDrop.hovering = false;
  };
}

function watchDom(onDrop: (paths: string[]) => void): () => void {
  let depth = 0;
  const hasFiles = (event: DragEvent) => event.dataTransfer?.types.includes(FILES_TYPE) ?? false;
  const enter = (event: DragEvent) => {
    if (!hasFiles(event)) return;
    depth += 1;
    fileDrop.hovering = true;
  };
  const over = (event: DragEvent) => {
    if (hasFiles(event)) event.preventDefault();
  };
  const leave = (event: DragEvent) => {
    if (!hasFiles(event)) return;
    depth = Math.max(0, depth - 1);
    if (depth === 0) fileDrop.hovering = false;
  };
  const drop = (event: DragEvent) => {
    if (!hasFiles(event)) return;
    event.preventDefault();
    depth = 0;
    fileDrop.hovering = false;
    const paths = Array.from(event.dataTransfer?.files ?? [], (file) => `${MOCK_DROP_FOLDER}${file.name}`);
    if (paths.length > 0) onDrop(paths);
  };
  window.addEventListener("dragenter", enter);
  window.addEventListener("dragover", over);
  window.addEventListener("dragleave", leave);
  window.addEventListener("drop", drop);
  return () => {
    window.removeEventListener("dragenter", enter);
    window.removeEventListener("dragover", over);
    window.removeEventListener("dragleave", leave);
    window.removeEventListener("drop", drop);
    fileDrop.hovering = false;
  };
}

/** Calls `onDrop` with the paths of files dropped on the window; returns the function that stops it. */
export function watchFileDrops(onDrop: (paths: string[]) => void): () => void {
  if (backendMode === "tauri") return watchTauri(onDrop);
  if (backendMode === "mock") return watchDom(onDrop);
  return () => undefined;
}
