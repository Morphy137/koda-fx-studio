# Phase 3 — Premium UI foundation (`app/`)

**Status:** tasks 3.1–3.8 done (2026-11-14), branch `feature/ui-foundation`. The acceptance
criterion's idle-CPU measurement (< 2 %) is not recorded; much of the visual review was done in a
browser against the mock backend, and several items were later checked in the real window by the
owner during Phases 4–9.

**Goal:** a branded, visual app where everything is configured with knobs, faders, curves and
meters rather than lists and paragraphs, plus persistence, tray and i18n.

## Owner requirements (2026-11-11)

Very visual, little text, uncluttered; icons with tooltips instead of long labels; advanced
settings folded away; **prevent two instances** (they would compete for the exclusive cable).

## Design decisions

* **Style "Retro-Mod Flat"** chosen by the owner: flat borderless blocks of solid colour, hard
  offset shadows, condensed uppercase type. Light text on orange, green and blue (as in the
  references).
* **No Mica** (`window-vibrancy` not used): translucency clashed with the flat opaque style.
* **Spectrum in Rust**: the FFT is computed in `core-service` with `realfft` and sent decimated
  (48 log bands), not computed in JavaScript.
* **Monitoring always starts off** at launch and is not persisted, like the software mute.
* **Development without Tauri**: `npm run dev` runs the app in a browser with a mock backend
  (`app/src/lib/audio/mock/`), loaded through a dynamic import only in development so it never
  reaches a build.

## Key files

| Area | Files |
|---|---|
| Tokens and themes (3.1) | `app/src/lib/ui/tokens.css`, `base.css`, `theme.svelte.ts` (themes `retro-cream`, `midnight-mod`, `mint-soda`, `sunset-tape`, `mono-ink`; accents; reduced motion), `hue.ts`, `motion.ts` |
| Primitives (3.2) | `app/src/lib/ui/primitives/` (buttons, switches, select, menus and context menu, tooltips, dialogs, popovers, tabs, toasts...), `layer/`, `toast/`, `icons/` (own SVG set) |
| Audio controls (3.2, 3.5) | `app/src/lib/ui/audio/`: `Knob`, `Fader`, `LevelMeter`, `LedMeter`, `GainReductionMeter`, `LoudnessBar`, `SpectrumBars`, `WaveformScope`, `EqGraph`, `SortableStrip`, plus helpers (`ballistics.ts`, `frameLoop.ts`, `canvasView.ts`, `eqMath.ts`, `meterShape.ts`, `valueControl.ts`) |
| Shell and navigation (3.3) | `app/src/lib/shell/` (`AppShell`, `TitleBar`, `WindowControls`, `Sidebar`, `nav.ts`, `shortcuts.ts`), `app/src/routes/` |
| Screens (3.4) | `app/src/lib/screens/{home,voice,device,settings,...}` |
| Stores | `app/src/lib/audio/*.svelte.ts` (Svelte 5 runes) over `api.ts` / `backend.ts` |
| Galleries | `/dev/primitives`, `/dev/audio` |
| Backend (3.6, 3.7) | `crates/core-service/src/storage/*`, `ui_prefs.rs`, `behavior.rs`; `app/src-tauri/src/{tray,window,presets,preferences}.rs` |
| i18n (3.8) | `app/src/lib/i18n/index.svelte.ts`, `locales/en.json`, `locales/es.json`; backend copy for the tray and dialogs in `core-service/src/locale.rs` |

## Implementation notes

### Meters at 60 fps on Canvas

Audio controls draw on `<canvas>` driven by a `requestAnimationFrame` loop (`frameLoop.ts`) that
sleeps when nothing animates, the tab is hidden or the element is off-screen. Snapshots arrive
at ~30 Hz (`audio://snapshot`); allocation-free one-pole ballistics with peak hold
(`ballistics.ts`, level bars 18 ms attack / 240 ms release in dB) smooth them at display rate.
The EQ curve shows the backend's exact biquad response (up to `MAX_EQ_RESPONSE_POINTS = 4096`
points per request); `eqMath.ts` approximates it locally only while a node is dragged or when no
backend curve is available.

### Voice screen (3.4)

Drag-and-drop module strip (`SortableStrip`) whose order is persisted as `chain_order`; the
backend moves chain slots (never inserts/removes, see Phase 2); per-module bypass; interactive
EQ curve with draggable band handles.

### Persistence (3.6)

* `%APPDATA%\KodaFX\settings.json` with `schema_version`, migrations, tolerant parsing, autosave
  (1 s quiet / 10 s max), atomic writes and a timestamped `.bak` when the file is damaged.
* User presets as `presets\*.fspreset` with export/import through native dialogs on the Rust side
  (the frontend needs no dialog permission and the service lock is never held during a dialog).
* Frontend preferences (theme, accent, locale, sidebar...) are an opaque JSON object stored by the
  backend with only size and shape checks (`ui_prefs.rs`, 64 KiB max).

### Tray, window and single instance (3.7)

Tray menu: show/hide, software mute, presets, engine switch, quit (later: stream mode), labelled
from the same dictionaries as the UI in the stored locale and rebuilt only when what it shows
changes. Close-to-tray. `tauri-plugin-single-instance` focuses the running window instead of
starting a second engine.

### i18n (3.8)

Dependency-free `t("semantic.key")` with `en` default and `es`; locale detected from stored
preferences or the system, switchable in Settings.

## Later evolution (cross-phase polish recorded in the session log)

* 2026-11-14/15: information popovers (`InfoPopover`), custom accent colour, concentric meter
  shapes, knobs dragged with Tauri cursor functions instead of web pointer lock, no stacked
  screen transitions.
* 2026-11-15: one compact card component (`CardTile` + `CardGrid`) for voices, presets and sounds;
  "Edit appearance" (name, colour, icon) stored as a UI-preference layer.
* 2026-11-19: `expandSlide` open/close animation, sequential screen transitions in `AppShell`,
  slider thumb centring, contrast fixes in `Kbd`, `TooltipLayer`, `ShortcutRow`.
* 2026-11-24: roving focus with arrows/Home/End in card grids, `aria-current` on the selected
  card, a live result counter; 9.1b/9.x layout polish (`AboutCard`, fixed-track theme cards).

## Testing

* `npm run check` (svelte-check) with 0 errors/warnings as the gate.
* Visual review against the mock backend at several window sizes and in all five themes.
* `node:test` unit tests for logic modules (for example `shell/issues.test.js`).

## Known limitations / unverified

* Recorded as unverified in the roadmap at the end of the phase: idle CPU, keyboard focus order,
  and a number of real-window behaviours (tray language, export/import dialogs, settings reload
  after restart); several of these were exercised later by the owner, but the CPU figure was
  never measured (it belongs to the open task 9.5).
