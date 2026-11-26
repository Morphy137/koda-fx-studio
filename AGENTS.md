# AGENTS.md — Koda FX

Project-specific rules for any AI agent working in this repository. Global user rules still apply; these override them where they conflict.

## Context
- Open-source desktop app (Windows 10 2004+ / Windows 11, x64) to process and control **any microphone**. The **Fifine K688** USB microphone (`VID_3142` / `PID_0068`) is the owner's mic and the reference model: it is an optional known-model profile (`MicProfile::FifineK688`), never a requirement.
- Owner: Morphy137. Open source under the MIT licence (`LICENSE`), public GitHub repo, distribution planned through the Microsoft Store. Never commit secrets, personal data, absolute user paths or third-party assets without a compatible licence; record every bundled third-party item in `THIRD_PARTY_NOTICES.md`.
- Source of truth for scope: `docs/proposal.md`. Source of truth for progress: `docs/roadmap.md` (update checkboxes and the "Session log" at the end of every session).

## Environment assumptions
- The owner's K688 is connected over **USB-C straight to the PC**. Nothing is plugged into the microphone's headphone jack: the owner's headphones are connected to the PC and are the default output. Monitoring goes there by default.
- The app **replaces Elgato Wave Link**, which is uninstalled. Never depend on, or route through, third-party software with overlapping functionality (Wave Link, Voicemod, etc.). The only external dependencies are signed VB-Audio virtual audio drivers.

## Stack (see `docs/adr/`)
- Rust workspace (`crates/*`) + Tauri 2 app (`app/src-tauri`) + SvelteKit 5 / TypeScript UI (`app/src`).
- Virtual devices: **VB-Cable** (signed). **Never** propose self-signed / test-signed kernel drivers: kernel anti-cheats (Vanguard, FACEIT, EAC, BattlEye) block test-signing mode.

## Architecture constraints
- `crates/dsp`, `crates/voice-fx`: pure DSP, no I/O, no OS calls. Unit-test every module.
- Anything that does I/O gets its own crate, for example `crates/soundboard` (file decoding). (Voice AI was dropped on 2026-11-19: there is no inference crate; see `docs/research/phase-8-rvc.md`.) Rust tools under `tools/` are binary crates added to the workspace `members`; research probes stay out of `default-members`.
- **Real-time audio thread rules**: no allocation, no locks/mutexes, no blocking I/O, no logging, no panics in the audio callback. Use preallocated buffers, lock-free SPSC ring buffers and atomics for parameter changes. Flush denormals.
- `crates/audio-engine`: WASAPI only (via the `windows` crate). Audio thread registered with MMCSS "Pro Audio". Stream modes (measured in Phase 0, see `docs/research/phase-0.md`):
  - **Capture (K688 or any microphone) and monitoring output: shared mode.** The microphone and the owner's headphones must stay usable by other apps; never open them in exclusive mode.
  - **Virtual cable output (`CABLE Input`): exclusive mode**, 48 kHz stereo 24-bit packed PCM. This is required for Stream Safe: a shared-mode stream to the cable is captured by Discord's full-screen share and duplicates the owner's voice; an exclusive stream is not. Handle `AUDCLNT_E_DEVICE_IN_USE` and `AUDCLNT_E_DEVICE_INVALIDATED`, and fall back to shared mode with a visible warning if exclusive mode is unavailable.
- Microphone-agnostic by default: the engine treats every capture endpoint the same (automatic choice = the saved device, else the Windows default capture endpoint; multi-channel mics are downmixed). Model-specific behaviour (channel 0 for a mono-as-stereo mic, hardware-mute detection by digital silence) lives behind a `MicProfile` detected by USB `VID/PID` (name only as fallback) and must never apply to other microphones.
- `crates/mic-device`: hardware access for the active microphone. Generic features (capture volume/mute through `IAudioEndpointVolume`) at the crate root work for any mic; K688-only features live in the `k688` module. K688 HID is **read-only by default**. Any write to the vendor channel (`UsagePage 0xFF00`, `Usage 0x55AA`) must be documented in `docs/protocol-k688.md` first, backed by a capture of official vendor software, and gated behind an explicit expert flag. Never fuzz or brute-force writes (risk of bricking). Hardware features are optional: the app must work fully with audio only.
- `crates/core-service`: the only crate the Tauri layer talks to.
- UI strings: never hardcoded. Use `t("semantic.key")` from `app/src/lib/i18n` and add keys to both `en.json` and `es.json`.
- Prefer MIT/BSD/Apache dependencies (the app is distributed: no GPL/LGPL/AGPL or unknown licences; MPL-2.0 is fine when used unmodified). Ask before adding heavy dependencies.

## Commands
```powershell
# From repo root
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check   # licences, advisories, sources (deny.toml)
# From app/
npm test           # frontend unit tests (node --test)
npm run check      # svelte-check (types)
npm run tauri dev  # run the app
```
Note: in PowerShell, `cargo ... 2>&1` reports a false failure; check `$LASTEXITCODE` instead.

## Git workflow
- `main` (stable) and `development` (integration). Never commit directly to either.
- Task branches from `development`: `feature/…`, `fix/…`, `refactor/…`, `chore/…`. One branch per roadmap phase or sub-phase.
- Conventional Commits in English. No AI co-author or attribution lines.

## Versioning and releases
- Version `A.B.C`, bumped by exactly +1 in the relevant number on every published release (lower numbers reset to 0):
  - `A` (major): big, important versions. `1.0.0` is reserved for the complete, stable app; until the owner declares it, stay on `0.B.C`.
  - `B` (minor): features or changes that don't reshape large parts of the app (new effects, a redesigned section, etc.).
  - `C` (patch): minor changes and bug fixes.
- Keep the version in sync in `Cargo.toml` (workspace), `app/src-tauri/tauri.conf.json` and `app/package.json`. The MSIX package uses `A.B.C.0`.
- Release = tag `vA.B.C` on `main` + GitHub release with `KodaFX-Setup-A.B.C.exe` (built with `scripts/build-setup.ps1`) and English release notes.
