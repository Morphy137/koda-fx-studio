# Phase 6 — Stream Safe (`crates/routing`)

**Status:** 6.2, 6.3, 6.4 and 6.6 done (2026-11-16 to 2026-11-18). **6.1 (per-process loopback)
deferred** and **6.5 (Stream mix for OBS) open**: shown disabled with an explanation. The
acceptance test (a real call with friends while sharing the screen with audio) is still pending.
Branches: `feature/stream-safe`, `feature/app-routing`, `feature/stream-safe-listen`,
`feature/titlebar-issues`.

**Goal:** share the screen with audio without anyone hearing themselves, nor the user twice.

Primary source: [`../research/phase-6-routing.md`](../research/phase-6-routing.md) (Spanish).

## Starting point from Phase 0

The voice to the virtual microphone was already solved in Phase 1: `CABLE Input` is written in
**exclusive** mode, which Discord does not capture when sharing the full screen (confirmed in a
real call). What remained: the **monitor** goes to the headphones in shared mode and *is*
captured. Stream Safe must work when the full screen is shared, so "share a window" is not a solution.

## Pieces

```mermaid
flowchart LR
    subgraph routing["fs-routing (Win32, own threads)"]
        SW["session worker<br/>IAudioSessionManager2,<br/>icons, peaks, roles"]
        RW["RouteWorker<br/>IAudioPolicyConfig (undocumented)<br/>3 s timeout"]
        LS["listen.rs<br/>'Listen to this device'"]
        PR["windows_processes.rs<br/>ToolHelp, foreground window"]
    end
    subgraph core["fs-core-service (pure policy)"]
        RS["routing_service.rs"]
        SS["stream_safe.rs<br/>evaluate(Inputs) → Findings"]
        AR["app_routing.rs"]
        LP["listen.rs"]
        CM["communications.rs"]
    end
    SW --> RS --> SS
    RW --> AR
    LS --> LP --> SS
    CM --> SS
    SS --> UI["Stream Safe screen<br/>+ title-bar alert"]
```

### 6.2 Apps with audio

`crates/routing/src/windows_backend.rs` enumerates every active render endpoint and its sessions
(`IAudioSessionManager2`), with process name, icon (`icon.rs`: `ExtractIconExW` + WIC, cached), version info
(`version_info.rs`) and live peak level, on a worker thread that owns its COM apartment.
Default endpoints per role are read with `GetDefaultAudioEndpoint` on that worker. Sessions of the
system sounds are grouped into one card; Koda FX itself is shown as "Your processed voice".

Fix during polish (2026-11-16): the default output appeared "unknown" because every output that
was not a known cable was treated as unknown, and `sessions_complete` was hard-wired to false.
Now "unknown" is shown only when the role query fails (with its error), an unreadable endpoint or
session is skipped and named instead of voiding the whole list, and `CABLE In 16ch` is no longer
treated as a physical output.

### 6.3 Per-app routing

Windows has no documented API to choose another process's output. The app uses the WinRT
activation factory of `Windows.Media.Internal.AudioPolicyConfig` — the interface behind Windows'
"Volume mixer" page — with the vtable layout described by EarTrumpet (MIT); the Rust declaration
(`crates/routing/src/windows_policy.rs`) was written from that description.

* Methods used: `SetPersistedDefaultAudioEndpoint`, `GetPersistedDefaultAudioEndpoint`,
  `ClearAllPersistedApplicationDefaultEndpoints` (vtable slots 25–27).
* **Build detection** with `RtlGetVersion` selects the IID: `downlevel` (19041–21389) or `21h2`
  (≥ 21390); unknown builds are unsupported. Both variants share the layout, so a wrong IID fails
  activation with `E_NOINTERFACE` instead of calling a wrong slot.
* Device ids are interface paths `\\?\SWD#MMDEVAPI#{id}#{e6327cad-...}`
  (`pack_render_id` / `unpack_render_id`); `eConsole` and `eMultimedia` are set together.
* `E_INVALIDARG` means "this process has no audio context now", not an API failure (measured:
  22 of 387 processes answered).
* `RouteWorker` (`policy.rs`) runs the policy on its own MTA thread behind the `AppRoutePolicy`
  trait. Unknown build, failed activation, any other error or a call over **3 s** switches the
  feature to *unsupported* for the session, with the failing step and `HRESULT` and a button to
  `ms-settings:apps-volume`. A hung policy thread costs only that thread.
* Rules: only on explicit user action; never Koda FX itself, system sounds, processes not in the
  session list or inactive devices; "Windows default" per app and "Reset all" (global, with
  confirmation). Windows persists the routes; the app keeps no copy and re-reads after every
  change.

### 6.4 Stream Safe assistant and stream mode

`crates/core-service/src/stream_safe.rs` evaluates one observation (`Inputs`) into findings with a
severity and a one-click action:

| Code | Severity | Action |
|---|---|---|
| `stream_safe.cable_shared` | problem | retry exclusive |
| `stream_safe.cable_unknown` | warning | inspect cable |
| `stream_safe.default_output_virtual` / `_unknown` | problem / warning | use a physical output / inspect |
| `stream_safe.communications_virtual` / `_unknown` | problem / warning | use a physical output / inspect |
| `stream_safe.communications_app_virtual` | problem | use a physical output |
| `stream_safe.app_routed_virtual` | warning | — |
| `stream_safe.sessions_incomplete` | warning | — |
| `stream_safe.voice_monitor`, `stream_safe.soundboard_monitor` | info | disable that monitor |
| `stream_safe.listen_enabled` / `_unknown` | problem / info | disable / inspect "Listen" |

`None` in an input means the check itself failed; it never stands for "not virtual".

* **"Listen to this device"** (`crates/routing/src/listen.rs`, 2026-11-18): read-only from the
  endpoint property store (an undocumented key, isolated in that file) for the K688 and
  `CABLE Output`. The fix opens the Recording tab of the Windows sound control panel; the app never
  writes the setting.
* **Stream mode** (session-only state in `core-service`, never persisted): mutes voice and soundboard
  monitoring while sharing. **Manual**: title-bar button, tray check item and global shortcut, kept
  in sync. No documented local API reveals that Discord is streaming, so automatic activation was
  not implemented.

### 6.6 Indicator

First as "Stream Safe ✓/⚠" pills; on 2026-11-18 replaced by a single title-bar alert
(`app/src/lib/shell/IssuesButton.svelte`, `issues.js`) that appears only when something is wrong
(engine, Stream Safe findings, soundboard load) and navigates to the screen that fixes it.

### Screen

"Mixer" was renamed **Stream Safe** (route `/mixer`) because it does not mix: a "configuration
review" with grouped findings and an "apps with audio" list; output changes live in each card's
⋯ menu ("Play on", virtual cables under their own heading); the communication app is marked with a
star; "Reset outputs" only appears when some app has its own route; the Stream mix sits in a folded
"Coming soon" section.

## Deferred / open

* **6.1 Per-process loopback** (`AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK`): proven viable in
  Phase 0 but only needed to feed the Stream mix.
* **6.5 Stream mix** needs a second virtual cable (VB-Cable A+B). The option is shown disabled
  with the reason; if a second cable is detected it says "not available yet". OBS can already
  capture per-app audio with "Application Audio Capture".

## Testing

* `crates/routing/tests/`: `route_worker.rs` and `worker.rs` (timeouts, unsupported transitions,
  with fakes), `diff.rs`; `#[ignore]` live tests `windows_policy.rs` (Set/Get/Clear round trip,
  per-process errors), `windows_sessions.rs`, `listen_hardware.rs`.
* `live_browser_route_round_trip` (in `core-service/src/routing_service.rs`): Chrome sent to
  another output, read back, restored. Windows moves the stream asynchronously, so session-based
  findings update on the next refresh (40 ms with the screen visible, 2 s otherwise).
* `crates/core-service/tests/stream_mode.rs` and unit tests of `evaluate`.
* Verified on Windows 11 build 26100 (`21h2` variant). The `downlevel` (Windows 10) variant is
  untested. `ClearAll` was never run live (it would clear every app's routes on the machine;
  gated by `FS_ALLOW_CLEAR_ALL=1`).

## Risks

* Undocumented API: a Windows update could change the IID (→ graceful manual fallback) or, in
  theory, the layout under the same IID (would call a wrong method; the live tests exist to catch
  it after big updates).
* Routing an app to `CABLE Input` puts its sound into the microphone (flagged), and the exclusive
  stream may leave that app silent while the engine runs.
* Apps that pick their own device (Discord, OBS, games) ignore the Windows per-app default.
