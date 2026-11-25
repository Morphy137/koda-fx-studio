# Phase 1 — Audio engine (`crates/audio-engine`)

**Status:** all tasks implemented (2026-11-11). Owner-verified on hardware: exclusive cable
output with no glitches, ~24 ms latency, headphone monitoring and touch-mute detection. Manual
tests still listed as pending in the roadmap: 30-minute Discord session, unplug/replug with the
`passthrough` example. Branch: `feature/audio-engine`.

**Goal:** a robust real-time pipeline: any microphone in, processed voice out to `CABLE Input`
and to a monitor device, surviving device changes.

## Design

```text
microphone --WASAPI shared--> capture thread --ring--> cable thread --exclusive--> CABLE Input
                                     |
                                     +--ring (only while monitoring)--> monitor thread --shared--> headphones
```

Three real-time threads, one per device clock, exchange stereo frames through `rtrb` SPSC rings.
A non-real-time **supervisor** thread owns the session. The control side reaches the real-time
threads only through atomics and SPSC queues. All `unsafe` code is confined to the private `sys`
module (`com.rs`, `client.rs`, `endpoint.rs`, `notify.rs`, `packet.rs`), each block with a
`SAFETY` comment and RAII ownership.

## Key modules

| Module | Responsibility |
|---|---|
| `src/lib.rs`, `engine.rs` | `Engine::start` (spawns the supervisor; first attempt times out after 15 s), runtime controls, `status()` snapshot |
| `config.rs`, `plan.rs`, `devices.rs`, `device_scan.rs` | Configuration, pure device planning (automatic vs. saved choices), classification (`Microphone`, `VirtualCable`, `Other`), `MicProfile` detection |
| `format.rs`, `convert.rs` | `WAVEFORMATEXTENSIBLE` building; real-time `f32` → 24-bit packed / 16-bit PCM conversion |
| `streams.rs` | Opening the three streams (setup phase, may allocate): exclusive format probing and buffer re-alignment, shared fallback with the failing `HRESULT` |
| `threads/{capture,cable,monitor}.rs`, `render.rs` | The real-time loops |
| `pipeline.rs` | Per-packet capture processing: mono extraction, mute detection, meters, the user's `Processor`, post-chain mix, ring hand-over (hardware independent, unit tested) |
| `drift/{compensator,controller,hermite,policy,frame}.rs` | Clock-drift compensation |
| `supervisor/{machine,core,wasapi,backend,fake,tracker}.rs` | Recovery logic as a pure state machine, its executor, the real and fake backends |
| `shared.rs`, `signals.rs`, `published.rs`, `status.rs`, `events.rs` | Atomics shared with the real-time threads; per-thread lifecycle flags; status and events for the caller |
| `silence.rs`, `mute_gate.rs` | Hardware-mute detection (K688 profile) and the voice gate (added in Phase 7) |
| `meter.rs`, `gain.rs`, `latency.rs` | Peak/RMS metering, click-free monitor gain (5 ms smoothing), latency estimate |

The `fs-dsp` side of the phase (task 1.6) defined the contract every later module implements:
`Processor { prepare, process, reset, latency_frames }`, `AudioBuffer`, and the reorderable
`ProcessorChain` with click-free bypass, lock-free commands and a garbage queue (see
[`../architecture.md`](../architecture.md#4-real-time-building-blocks)).

## Algorithms

### Event-driven render

Exclusive streams receive the whole device buffer on every event. Shared streams keep about one
device period queued: `writable = target_padding − current_padding`, with
`target_padding = min(period, buffer)` (`drift/policy.rs`).

### Drift compensation (task 1.5)

The roadmap planned `rubato`; a smaller custom resampler was used instead because it must read
frame by frame straight from the lock-free ring without intermediate buffers.

* **Hermite interpolation** (`drift/hermite.rs`) between `y0` and `y1` with neighbours `y−1`,
  `y2`, fraction `t ∈ [0, 1)`:

  ```text
  c1 = ½(y1 − y−1)
  c2 = y−1 − 2.5·y0 + 2·y1 − ½·y2
  c3 = ½(y2 − y−1) + 1.5(y0 − y1)
  y(t) = ((c3·t + c2)·t + c1)·t + y0
  ```

  The resampler consumes `ratio` input frames per output frame on average; stereo frames share
  one phase.

* **PI controller on the ring fill** (`drift/controller.rs`). With `e = fill − target` (frames)
  and ratio offset `u = r − 1`, the plant is `de/dt = −fs·u`. Choosing
  `u = kp·e + ki·∫e dt` gives `e'' + fs·kp·e' + fs·ki·e = 0`, so for natural frequency `ωn` and
  damping `ζ`:

  ```text
  kp = 2ζωn / fs        ki = ωn² / fs        (ωn = 0.5 rad/s, ζ = 1)
  ```

  The fill is low-pass filtered first (τ = 0.25 s), the integral term is clamped (anti-windup)
  and the ratio is limited to `1 ± 0.005`.

* **Targets:** target fill = capture period + margin (cable 2 ms → 576 frames at 48 kHz;
  monitor 5 ms). Playback starts at `target + (capture_period − request)/2` so it is safe
  wherever it lands in a capture burst; above 4× target the ring is resynchronised.

### Supervisor (tasks 1.2 and 1.7)

`supervisor/machine.rs` contains no clocks, threads or devices: the caller passes the current
time with every input (`Start`, `Tick`, device notification, stream failure...) and executes the
returned actions. Two independent paths:

* **Voice** (capture + cable): `NotStarted → Attempting → Running`, falling to
  `Waiting { retry_at }` with exponential backoff (0.5 s doubling to 5 s) when a session cannot
  start or ends; `Lost` if the processor was lost.
* **Monitor**: `Off / Attempting / Running / Backoff / Unavailable`; restarts on its own and never
  touches the voice path ("a monitor failure cannot cut the voice").
* **Cable fallback**: `Settled / Fallback { retry_at } / Retrying`; exclusive mode is retried
  every 10 s while running shared.
* **Notifications** from `IMMNotificationClient` (whose callbacks only send a wake-up) are
  debounced: 250 ms of quiet, at most 1 s.

The supervisor keeps the caller's processor alive across sessions: it travels into the capture
thread through a hand-off channel after the thread started (a failed spawn never drops it) and
comes back through the join handle.

### Capture specifics (task 1.3)

* Any capture endpoint is accepted; automatic choice = saved device, else the Windows default
  capture endpoint (fixed in Phase 2: `CABLE Output` is never picked automatically).
* A profile that is "mono presented as multichannel" (the K688) takes channel 0; any other
  multichannel microphone is averaged.

## Problems hit and fixes

* **A monitor failure stopped the voice** in the first version → the monitor became its own path
  in the state machine.
* **Monitor drift loop glitches** (found 2026-11-16 by ear, commit `b2312eb`): the monitor
  requests a whole capture period per event, so the fill it sampled depended on where the request
  fell in the capture burst cycle. Whenever drift carried a burst across a request the sampled
  fill jumped by 480 frames, the controller swung to its 0.5 % limit and playback underran (up
  to 160 dropouts per minute in simulation). Fix: the capture thread stamps each burst and the
  monitor removes from the steered fill the part of the last burst that arrived ahead of a
  steady producer (`policy::producer_lead_frames`). An offline simulation with THD+N analysis
  and regression tests for ±50–500 ppm offsets and a mid-session clock change were added
  (`threads/monitor_tests.rs`). The cable path was left unchanged. In the same session the
  monitor gain stopped hard-clipping at high gain.
* **Release builds use `panic = "abort"`**, so a panic in the capture thread ends the app instead
  of being reported; Phase 9.4 added a panic hook that logs synchronously first.

## Testing

* Pure logic with no hardware: the state machine (`supervisor/machine.rs` tests), the supervisor
  end to end against `supervisor/fake.rs` with a fake clock (`core_tests.rs`), device planning,
  queue policy, PI loop (closed loop cancels a constant clock offset), Hermite resampler
  (exactness on lines, 1 kHz sine residual at extreme ratios).
* `pipeline.rs` tests: downmix rules, profile quirks, mute detection.
* `threads/monitor_tests.rs`: the capture pipeline feeds the monitor ring and the drift
  compensator offline, comparing the monitor and cable outputs.
* `examples/passthrough` for manual checks (`--seconds`, `--events-only`, `--monitor`).
* `tests/engine_failure_live.rs` (`#[ignore]`, added in 9.4) forces a live failure.

## Known limitations and open items

* The switch back from shared to exclusive mode was not verified on hardware (only reachable by
  disabling exclusive control on `CABLE Input`). Measured: if another app holds the cable in
  exclusive mode, shared mode fails too, so the engine stays in `Reconnecting` until it is free.
* Manual acceptance tests (30 min in Discord, unplugging the microphone and headphones) are
  still listed as pending in `roadmap.md`.
