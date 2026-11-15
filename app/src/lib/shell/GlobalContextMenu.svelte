<script lang="ts">
  // The WebView's native context menu never appears: a right click anywhere that has no menu of
  // its own opens this one. In development, Shift + right click still opens the native menu so
  // the inspector remains reachable.
  import { goto } from "$app/navigation";
  import { app, engine } from "$lib/audio";
  import { t } from "$lib/i18n/index.svelte";
  import { Menu, type MenuItem, type Point } from "$lib/ui";
  import { SETTINGS_PATH } from "./nav";
  import { MUTE_SHORTCUT } from "./shortcuts";

  let open = $state(false);
  let point = $state<Point | null>(null);
  let editable = $state<HTMLInputElement | HTMLTextAreaElement | null>(null);

  function editableTarget(target: EventTarget | null): HTMLInputElement | HTMLTextAreaElement | null {
    return target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement ? target : null;
  }

  function onContextMenu(event: MouseEvent) {
    if (event.defaultPrevented || (import.meta.env.DEV && event.shiftKey)) return;
    event.preventDefault();
    editable = editableTarget(event.target);
    point = { x: event.clientX, y: event.clientY };
    open = true;
  }

  async function paste() {
    const text = await navigator.clipboard.readText().catch(() => "");
    editable?.focus();
    if (text) document.execCommand("insertText", false, text);
  }

  const editItems = $derived<MenuItem[]>([
    { id: "cut", label: t("common.cut"), icon: "copy", onselect: () => document.execCommand("cut") },
    { id: "copy", label: t("common.copy"), icon: "copy", onselect: () => document.execCommand("copy") },
    { id: "paste", label: t("common.paste"), icon: "import", onselect: () => void paste() },
    { kind: "separator" },
  ]);

  const items = $derived<MenuItem[]>([
    ...(editable ? editItems : []),
    ...(app.phase === "ready"
      ? ([
          {
            id: "mute",
            label: engine.muted ? t("titlebar.unmute") : t("titlebar.mute"),
            icon: engine.muted ? "microphone" : "microphone-off",
            shortcut: MUTE_SHORTCUT,
            onselect: () => void engine.toggleMuted(),
          },
          {
            id: "engine",
            label: engine.running ? t("common.stop") : t("common.start"),
            icon: engine.running ? "stop" : "play",
            onselect: () => void engine.toggleEngine(),
          },
          { kind: "separator" },
        ] satisfies MenuItem[])
      : []),
    { id: "back", label: t("common.back"), icon: "arrow-left", onselect: () => history.back() },
    { id: "reload", label: t("common.reload"), icon: "refresh", onselect: () => location.reload() },
    { kind: "separator" },
    { id: "settings", label: t("nav.settings"), icon: "gear", onselect: () => void goto(SETTINGS_PATH) },
  ]);
</script>

<svelte:window oncontextmenu={onContextMenu} />
<Menu bind:open anchor={point} {items} label={t("shell.context.label")} />
