# AGENTS.md — Koda FX

Project rules for any AI agent working in this repository. They override generic agent rules where they conflict.

## Context
- Open-source desktop app (Windows 10 2004+ / Windows 11, x64) to process and control **any microphone**: voice chain, voice effects, soundboard, echo cancellation and Stream Safe, sent to apps through a virtual cable.
- MIT licence (`LICENSE`), public GitHub repo, distribution through GitHub releases and, later, the Microsoft Store. Never commit secrets, personal data, absolute user paths or third-party assets without a compatible licence; record every bundled third-party item in `THIRD_PARTY_NOTICES.md`.
- Current architecture: `docs/architecture.md`; per-phase technical history: `docs/implementation/`. Progress: `docs/roadmap.md` (keep its checkboxes up to date). Decisions: `docs/adr/`.

## Stack
- Rust workspace (`crates/*`) + Tauri 2 app (`app/src-tauri`) + SvelteKit / Svelte 5 / TypeScript UI (`app/src`).
- Virtual device: **VB-Cable** (signed, installed by the user, never bundled). **Never** propose self-signed / test-signed kernel drivers: kernel anti-cheats (Vanguard, FACEIT, EAC, BattlEye) block test-signing mode.
- The app is self-contained: never depend on, or route through, third-party software with overlapping functionality. The only external dependency is the VB-Audio driver.

## Architecture constraints
- `crates/dsp`, `crates/voice-fx`: pure DSP, no I/O, no OS calls. Unit-test every module.
- Anything that does I/O gets its own crate (for example `crates/soundboard` for file decoding). Rust tools under `tools/` are binary crates in the workspace `members`; research probes stay out of `default-members`.
- **Real-time audio thread rules**: no allocation, no locks/mutexes, no blocking I/O, no logging, no panics in the audio callback. Use preallocated buffers, lock-free SPSC ring buffers and atomics for parameter changes. Flush denormals.
- `crates/audio-engine`: WASAPI only (via the `windows` crate), audio thread registered with MMCSS "Pro Audio". Stream modes (see `docs/research/phase-0.md`):
  - **Microphone capture and monitoring output: shared mode.** The user's microphone and headphones must stay usable by other apps; never open them in exclusive mode.
  - **Virtual cable output (`CABLE Input`): exclusive mode**, 48 kHz stereo 24-bit packed PCM. Required for Stream Safe: a shared-mode stream to the cable is captured by Discord's full-screen share and duplicates the voice; an exclusive stream is not. Handle `AUDCLNT_E_DEVICE_IN_USE` and `AUDCLNT_E_DEVICE_INVALIDATED`, and fall back to shared mode with a visible warning if exclusive mode is unavailable.
- Microphone-agnostic by default: every capture endpoint is treated the same (automatic choice = the saved device, else the Windows default capture endpoint; multi-channel mics are downmixed). Model-specific behaviour lives behind a `MicProfile` detected by USB `VID/PID` (name only as fallback) and must never apply to other microphones. The only profile today is the Fifine K688 (`VID_3142` / `PID_0068`).
- `crates/mic-device`: generic features (capture volume/mute through `IAudioEndpointVolume`) at the crate root; model-specific features in their own module (`k688`). Microphone HID access is **read-only by default**. Any write to a vendor channel must be documented in `docs/protocol-k688.md` (or the model's protocol doc) first, backed by a capture of official vendor software, and gated behind an explicit expert flag. Never fuzz or brute-force writes (risk of bricking). Hardware features are optional: the app must work fully with audio only.
- `crates/core-service`: the only crate the Tauri layer talks to.
- UI strings: never hardcoded. Use `t("semantic.key")` from `app/src/lib/i18n` and add keys to both `en.json` and `es.json`.
- Text and icons on solid colour fills are always light (white or cream) in every theme; if contrast is short, darken the fill. `app/src/lib/ui/tokens.contrast.test.js` enforces it.
- Prefer MIT/BSD/Apache dependencies (no GPL/LGPL/AGPL or unknown licences; MPL-2.0 is fine when used unmodified). `cargo deny check` must pass. Ask before adding heavy dependencies.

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
- `main` (stable releases) and `development` (integration). Never commit directly to either.
- Task branches from `development`: `feature/…`, `fix/…`, `refactor/…`, `chore/…`.
- Conventional Commits in English. No AI co-author or attribution lines.

## Versioning and releases
- Version `A.B.C`, bumped by exactly +1 in the relevant number on every published release (lower numbers reset to 0):
  - `A` (major): big versions. `1.0.0` is reserved for the complete, stable app; until then stay on `0.B.C`.
  - `B` (minor): features or changes that don't reshape large parts of the app (new effects, a redesigned section, etc.).
  - `C` (patch): minor changes and bug fixes.
- Keep the version in sync in `Cargo.toml` (workspace), `app/src-tauri/tauri.conf.json` and `app/package.json` (plus `app/package-lock.json`); `scripts/build-setup.ps1` checks they agree. The MSIX package uses `A.B.C.0`.
- Release = merge `development` into `main`, tag `vA.B.C`, and publish a GitHub release with `KodaFX-Setup-A.B.C.exe` (built with `scripts/build-setup.ps1`) and English release notes. The release notes are the changelog.
- Website (`https://koda.mrmorphy.com`, separate repo `koda-fx-web`): it reads the latest release only while it builds. Publishing a release runs `.github/workflows/web-redeploy.yml`, which calls the Vercel deploy hook so the site shows and downloads the new version. For that to work:
  - Create the tag from `main`, after the merge: the workflow runs from the tagged commit, so that commit must contain `web-redeploy.yml`.
  - Attach the installer before publishing. The site links to the first `.exe` asset of the release, so attach only one.
  - Publish it as a stable release by hand or with a personal `gh` login. Drafts and pre-releases do not update the site, and neither does a release published by a workflow with `GITHUB_TOKEN`.
  - Afterwards, check that the "Redeploy website" run passed and that the site offers the new version. If not, run it by hand: `gh workflow run web-redeploy.yml --ref main`.
  - The hook URL lives only in the `VERCEL_DEPLOY_HOOK` Actions secret. Never print or commit it.
