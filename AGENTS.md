# AGENTS.md — Fifine Studio

Project-specific rules for any AI agent working in this repository. Global user rules still apply; these override them where they conflict.

## Context
- Personal-use desktop app (Windows 10 2004+ / Windows 11, x64) to process and control a **Fifine K688** USB microphone (`VID_3142` / `PID_0068`).
- Owner: Morphy137. Not distributed. Private GitHub repo.
- Source of truth for scope: `docs/proposal.md`. Source of truth for progress: `docs/roadmap.md` (update checkboxes and the "Session log" at the end of every session).

## Stack (see `docs/adr/`)
- Rust workspace (`crates/*`) + Tauri 2 app (`app/src-tauri`) + SvelteKit 5 / TypeScript UI (`app/src`).
- Virtual devices: **VB-Cable** (signed). **Never** propose self-signed / test-signed kernel drivers: kernel anti-cheats (Vanguard, FACEIT, EAC, BattlEye) block test-signing mode.

## Architecture constraints
- `crates/dsp`, `crates/voice-fx`: pure DSP, no I/O, no OS calls. Unit-test every module.
- **Real-time audio thread rules**: no allocation, no locks/mutexes, no blocking I/O, no logging, no panics in the audio callback. Use preallocated buffers, lock-free SPSC ring buffers and atomics for parameter changes. Flush denormals.
- `crates/audio-engine`: WASAPI only (via the `windows` crate). Audio thread registered with MMCSS "Pro Audio".
- `crates/device-k688`: HID **read-only by default**. Any write to the vendor channel (`UsagePage 0xFF00`, `Usage 0x55AA`) must be documented in `docs/protocol-k688.md` first and gated behind an explicit expert flag. Never fuzz or brute-force writes (risk of bricking).
- `crates/core-service`: the only crate the Tauri layer talks to.
- UI strings: never hardcoded. Use `t("semantic.key")` from `app/src/lib/i18n` and add keys to both `en.json` and `es.json`.
- Prefer MIT/BSD/Apache dependencies (personal use, but keep it clean). Ask before adding heavy dependencies.

## Commands
```powershell
# From repo root
cargo test --workspace
cargo clippy --workspace --all-targets
cargo fmt --all
# From app/
npm run check      # svelte-check (types)
npm run tauri dev  # run the app
```
Note: in PowerShell, `cargo ... 2>&1` reports a false failure; check `$LASTEXITCODE` instead.

## Git workflow
- `main` (stable) and `development` (integration). Never commit directly to either.
- Task branches from `development`: `feature/…`, `fix/…`, `refactor/…`, `chore/…`. One branch per roadmap phase or sub-phase.
- Conventional Commits in English. No AI co-author or attribution lines.
