// State of the edit panel (`SoundEditor`): which sound it edits and what to focus when it opens.
export type EditorFocus = "name" | "first";

class SoundEditorState {
  open = $state(false);
  /** Id of the sound being edited. */
  id = $state<string | null>(null);
  focus = $state<EditorFocus>("first");

  show(id: string, focus: EditorFocus = "first"): void {
    this.id = id;
    this.focus = focus;
    this.open = true;
  }

  close(): void {
    this.open = false;
  }
}

export const soundEditor = new SoundEditorState();
