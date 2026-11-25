# Phase 9 — Polish and 1.0

**Status:** in progress. Acceptance criterion for the phase: one week of daily use without failures.

| Task | Status | Branch |
|---|---|---|
| 9.1 First-run wizard | done (2026-11-24) | `pull/first-run-489e8a` |
| 9.1b First-run polish (after the real test) | done (2026-11-25) | `pull/first-run-polish-88d95a` |
| 9.2 Per-app profiles | done (2026-11-24) | `pull/app-profiles-d5d19e` |
| 9.3 Start with Windows and resume last state | done (2026-11-24) | `pull/autostart-bc7d4b` |
| 9.4 Robustness: logs, engine recovery, local error report | done (2026-11-24) | `feature/robustness-logging` |
| **9.5 Performance: profiling and final budget (engine < 5 % CPU without AI)** | **open** | — |
| 9.6 NSIS installer | done (2026-11-24) | `chore/nsis-installer` |
| 9.6b Koda FX Setup (branded installer) | done (2026-11-24/25) | `feature/branded-setup`, `pull/setup-polish-d844ed` |
| **9.7 User documentation (`docs/user-guide.md`, es/en)** | **open** | — |
| **9.8 Release: merge `development` → `main`, tag `v1.0.0`** | **open** | — |

---

## 9.1 First-run wizard

**Goal:** detect the microphone, install or verify VB-Cable, measure room noise, pick a preset and
configure the call app, with progress that survives closing the app and restarting Windows.

### `crates/system-setup` (`fs-system-setup`)

VB-Cable is **never bundled or downloaded** by the app (its licence does not allow redistribution):

1. **Detection** — the uninstall key `VB:VBCABLE` and the active `CABLE Input`/`CABLE Output`
   endpoints.
2. **Finding the pack** — `VBCABLE_Driver_Pack*.zip` in the user's Downloads folder, or a file or
   folder the user picks (`pack.rs`, pure decisions).
3. **Extraction** — with Windows' own `tar.exe` into a fresh temporary folder.
4. **Signature** — `Get-AuthenticodeSignature` must report a valid signature by VB-Audio.
5. **Install** — `VBCABLE_Setup_x64.exe` launched elevated (UAC); a declined UAC prompt is
   distinguished from a failure.
6. **Restart** — offered under confirmation; never forced.

OS calls are isolated in `system.rs`; everything that decides (which file is a pack, which signer is
trusted, whether Windows restarted) is a pure function.

### `crates/core-service/src/first_run.rs`

* Progress stored in the preferences object under the backend-owned key `first_run`, so a frontend
  save never overwrites it.
* Pure evaluation of devices (VB-Cable, a microphone — noting the K688 profile —, a monitor output)
  and of the VB-Cable phases: `present`, `missing`, installer running, **restart pending** (with the
  boot time recorded, so a later launch knows whether Windows has restarted since), skipped.
* `probe_components` is the only function that asks the system.

### UI (`app/src/lib/setup/`)

`SetupWizard` → **components** (`ComponentsStep`, `CableInstall`, microphone with hot-plug wait,
monitor output) → **quick setup** (`QuickSetup`: `MicStep`, `NoiseStep` using the gate's *learn
silence* to measure the room, `PresetStep`, call-app guide) → **tour** (`TourOverlay`, focusing real
elements marked `data-tour`, keyboard arrows/Home/End/Esc, reduced motion, small windows). The
wizard is skipped when everything is present, never shows while the window is hidden
(`--autostart`), offers "Later" with a title-bar reminder, and can be repeated from Settings ›
About ("Repeat setup", "Repeat tour"). Pure flow logic in `flow.js` and `tour.js` with
`node:test` tests. The mock backend has scenarios (`?setup=cable_missing|reboot_pending|reboot_stale|no_mic|no_output|ready|done`,
`__fsMock.setupInstall(...)`, `__fsMock.plugMic(...)`).

### Testing

Rust tests for state transitions, evaluation, pack discovery, real zip extraction, and live
detection of the driver and of the signature on the development machine (`probe_components`:
cable ready, K688, 2 microphones, 3 outputs); 33 JS tests; every wizard branch in the browser with
the mock.

### Open

The full install path (install → restart → resume) was not run on a machine without VB-Cable.
Without VB-Cable the engine cannot start (it needs a voice output), so "skip" only lets the user
explore unless another output is chosen on the Device screen; a monitor-only mode was suggested.

## 9.1b First-run polish

Found during the owner's real test (`docs/roadmap.md`, 2026-11-25):

* **Freeze / "Not responding" (and a "Later" that seemed to close the app).** Window callbacks
  (moved, resized, close requested), tray menu, global shortcuts and synchronous commands ran on the
  UI thread and waited for `Mutex<AudioService>` while the engine held it opening devices (a cable
  whose driver waits for a restart can take seconds). Fix: `app/src-tauri/src/offload.rs`, a single
  ordered worker for everything those callbacks do with the lock; `CloseRequested` uses `try_lock`
  with a cached `close_to_tray`; synchronous commands became `#[tauri::command(async)]`.
* **Restart detection after installing VB-Cable**: exit codes 3010/1641, the `VBAudioVACWDM` device
  node with `DN_NEED_RESTART` / `CM_PROB_NEED_RESTART` (CfgMgr32), or a fresh install in this
  session. The pending state persists until the boot time changes, with "Restart now", "Later" and
  "Continue without restarting" (when the endpoints already exist).
* The Discord step became a generic **Apps** step (`QuickSetupStep::Apps`, `#[serde(alias = "discord")]`
  keeps old progress files valid), with pins inside the illustration; content centred with tabs and
  fixed Back/Next; short VB-Cable intro; missing microphone retried automatically.
* Open: the real install on a clean machine; the preview "jump" did not reproduce in the mock;
  confirm push-to-talk responsiveness now that global shortcuts go through the worker.

## 9.2 Per-app profiles

* Rules `process → preset` (and optionally a voice character), condition **while running** or **in
  the foreground**; master switch off by default; at most 64 rules.
* `crates/core-service/src/app_profiles.rs` (pure): rules evaluated in list order, first enabled
  match wins; the first switch remembers the preset/character that were active and restores them
  when no rule matches; moving between rules keeps the original state; a **manual change while a
  rule is active is respected** — the switcher stops acting for that rule and restores nothing until
  the process exits and starts again.
* `app/src-tauri/src/app_profiles.rs`: a watcher thread (not the audio thread) reads processes with
  ToolHelp and the foreground window (`GetForegroundWindow`, via `fs-routing`'s
  `windows_processes.rs`) every 1.5 s, without the service lock, only while the feature is on;
  emits `app-profiles://status` for the title-bar indicator.
* Stored under the backend-owned preference key `app_profiles`. UI in Settings › "App profiles".
* Open: test with a real game; the restored preset is the saved one (unsaved edits of the previous
  preset are not kept).

## 9.3 Start with Windows and resume the last state

* `tauri-plugin-autostart`: a per-user `Run` entry named **`Koda FX`** (`RUN_ENTRY_NAME`, a test
  compares it with `productName` so the NSIS uninstaller removes the right value) launching with
  `--autostart`, which keeps the window in the tray; a second launch with that argument does not show
  the window.
* The persisted `launch_at_login` (off by default) is the source of truth and is re-applied at every
  launch.
* `last_session` in `settings.json` (`core-service/src/last_session.rs`): window position, size and
  maximised state (discarded if off every monitor), and whether the engine was on according to the
  user's last action (quitting does not count as stopping), with the option "Remember if the engine
  was off".
* Already persisted: devices, preset, character, FX master, gains, behaviour, tray, close-to-tray.
  Deliberately not persisted: mute, monitoring, stream mode.
* Open: a real Windows restart with the option on.

## 9.4 Robustness

* **Logging** (`app/src-tauri/src/logging.rs`): `tracing` everywhere outside the audio threads (no
  `eprintln!`), daily files in `%LOCALAPPDATA%\KodaFX\logs` (7 kept), synchronous writes so a panic
  reaches the disk before `abort`; level from `KODA_FX_LOG` (`EnvFilter`, default `info`). Panic
  hook with thread, location and backtrace.
* **Engine recovery** (`core-service/src/recovery.rs` + `AudioService::supervise_engine`): the
  engine's own supervisor already reconnected after `AUDCLNT_E_DEVICE_INVALIDATED`; on top of it, if
  the supervisor dies or ends `Failed` (processor lost), the service rebuilds the engine with a new
  chain, backoff 1 s → 30 s, reset after 60 s stable; shown as `engine_recovering` in the title-bar
  alert.
* **Glitch watch**: underrun and discontinuity counters are read from atomics on the control thread
  and logged at most every 30 s.
* **Local report** (Settings › About): open logs folder; "Copy diagnostic report" with version,
  Windows build, device names, engine state and the last 50 warnings/errors, home folder masked
  (`core-service/src/diagnostics.rs`). Nothing is sent.
* Testing: unit tests (backoff, report, masking, recent-error layer, rolling file), 13 JS tests of the
  alert. The live failure test `cargo test -p fs-audio-engine --test engine_failure_live -- --ignored`
  could not run at the time because `CABLE Input` was held exclusively by another instance.

## 9.5 Performance — open

Planned: profiling and a final budget (engine < 5 % CPU without AI). Existing material to start
from: per-module costs in [`../research/phase-4-pitch.md`](../research/phase-4-pitch.md) and
[`../research/phase-4-vocoder-autotune.md`](../research/phase-4-vocoder-autotune.md), RNNoise
0.43 % and saturation 0.24 % of a block (Phase 2), DFN3 ~2 % of a core (Phase 8), and
`cargo bench -p fs-dsp` for the chain. The UI idle CPU of the Phase 3 criterion was never measured.

## 9.6 NSIS installer

Tauri bundler, `bundle.targets = ["nsis"]` only, `installMode: currentUser` (no admin,
`%LOCALAPPDATA%\Koda FX`), English/Spanish with a selector, Start-menu shortcut plus optional
desktop one, WebView2 through the silent bootstrapper, wizard images generated from the icon
(`app/src-tauri/installer/make_images.py`), and a hook (`installer/hooks.nsh`) that deletes
`%APPDATA%\KodaFX` (and the legacy folder) only when "Delete app data" is ticked. Audit: static CRT,
DFN3 model embedded, no DLLs or `bundle.resources`. Result ~14.5 MiB. Silent install/uninstall
verified (`/S`): the app starts in the tray, shortcuts and registry entry created and removed, user
data kept. Full description: [`../installer.md`](../installer.md).

## 9.6b Koda FX Setup (branded installer)

**Why:** the NSIS template handles files, shortcuts, the "Installed apps" entry, the uninstaller
and upgrades well; rewriting that would add risk, and no NSIS skin can look like the app. A small
Tauri app can, and WebView2 is already a requirement.

* `tools/setup` (`koda-fx-setup`): `build.rs` embeds the NSIS payload from `KODA_SETUP_PAYLOAD`
  (and the expected exe size from `KODA_SETUP_APP_EXE` for progress). Modules: `install.rs`
  (`/S /D=<dir>` with `/D=` raw and last; uninstall `uninstall.exe /S _?=<dir>` then cleanup;
  "delete my data" replicates the NSIS hook because a silent uninstall ignores that checkbox),
  `install_state.rs` (HKCU Uninstall entry), `version.rs` (upgrade/repair/downgrade), `disk.rs`
  (folder validity, free space and a write probe), `processes.rs` (running-app detection by exact
  path, `--quit`, forced termination, un-elevated launch), `webview2.rs` (registry check before any
  window; otherwise run the classic NSIS UI; `--classic` forces it), `log.rs`, `commands.rs`.
* UI in `app/src/setup` (built with `vite.setup.config.js` to `app/build-setup`), importing the
  app's design system and dictionaries through `$lib` (`setup.*` keys): welcome with the animated
  Koda mascot, options (folder, desktop shortcut, start with Windows), progress, done, maintenance
  (update, repair, older version with warning, open, uninstall keeping or deleting data).
* Hand-off: "Start with Windows" is passed through `%APPDATA%\KodaFX\setup-handoff.json`, consumed
  by the app at launch (`installer_handoff.rs`); only a "yes" is handed over so a "no" never
  overwrites an earlier choice. The app stays the only writer of its settings and `Run` entry.
* Running app: detected by exact install path and closed with `koda-fx.exe --quit`, which the single
  instance forwards to the running one (it saves and exits); retry or force after 10 s.
* Cancelling a fresh install rolls back; upgrades and repairs cannot be cancelled mid-way.
* One command: `scripts/build-setup.ps1` (app + NSIS + setup; `-SkipApp` reuses the NSIS).
  Output `Koda FX Setup <version>.exe` (19.26 MiB at 0.1.0).
* Polish (`pull/setup-polish-d844ed`): transparent window without DWM shadow and a rounded clipped
  frame, compact EN/ES selector, pending steps ticked one by one at the end, summary with a 5 s
  countdown that stops on any interaction, `?mock=fast`.
* Verified for real with the ignored test `real_install_cycle` against the real NSIS (fresh install,
  launch + `--quit`, refusal while running, repair, uninstall keeping data, cancelled install
  rollback) and the `--classic` path. Open: clicking through the real window, a machine without
  WebView2, a real 0.1.0 → 0.1.1 upgrade.

## 9.7 User documentation — open

`docs/user-guide.md` (Spanish and English) does not exist yet. This technical documentation
(`docs/architecture.md`, `docs/implementation/`) is developer-facing and does not replace it.

## 9.8 Release — open

Merge `development` into `main` and tag `v1.0.0`, after 9.5 and 9.7 and the phase acceptance
criterion (one week of daily use without failures).
