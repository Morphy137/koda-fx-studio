# Third-party notices

Koda FX is licensed under the MIT licence (see [`LICENSE`](LICENSE)). It is built on third-party
software and data listed here. Audited on 2026-11-26 from `Cargo.lock` (target
`x86_64-pc-windows-msvc`) and `app/package-lock.json`; rerun the audit whenever dependencies change.

**Result:** every dependency that ships in the app or its setup is under a permissive licence (MIT,
Apache-2.0, BSD, ISC, Zlib, Unicode-3.0, CC0) or MPL-2.0 used unmodified. No GPL, LGPL, AGPL or
unknown licences. See [Items to review before public or Store release](#items-to-review-before-public-or-store-release).

## Attributions that must ship with the binaries

The MIT, BSD and Apache-2.0 licences require their copyright and licence text to accompany binary
distributions. They ship in one file, `THIRD-PARTY-LICENSES.txt`, which also carries the table
below; see [Licence bundle](#licence-bundle).

| Component | Used for | Licence | Notice |
|---|---|---|---|
| [DeepFilterNet3](https://github.com/Rikorose/DeepFilterNet) model and inference code, via [`deep-filter-rt`](https://crates.io/crates/deep-filter-rt) | High-quality noise suppression; the ONNX model is embedded in the binary | MIT OR Apache-2.0 (code and weights) | Copyright (c) Hendrik Schröter. Weights licensed like the code since upstream commit `7b14b89`; see the crate's `NOTICE.md`. |
| [RNNoise](https://github.com/xiph/rnnoise) via [`nnnoiseless`](https://github.com/jneem/nnnoiseless) | Light noise suppression; model weights embedded | BSD-3-Clause | Copyright (c) 2005-2017 Xiph.Org Foundation, (c) 2007-2017 Jean-Marc Valin, (c) 2017 Mozilla, (c) 2003-2004 Mark Borgerding, (c) 2020 Joe Neeman (see the crate's `COPYING`). |
| [WebRTC](https://webrtc.org) audio processing (AEC3) via [`sonora`](https://github.com/dignifiedquire/sonora) (`sonora*` 0.3.0, pure-Rust port) | Acoustic echo cancellation | BSD-3-Clause | Copyright (c) 2011, The WebRTC project authors; Rust port copyright (c) the Sonora contributors (see the crates' `LICENSE`). |
| [Symphonia](https://github.com/pdeljanov/Symphonia) (`symphonia*` 0.5.5) | Soundboard / impulse-response decoding (WAV, MP3, OGG Vorbis, FLAC) | MPL-2.0 | Used unmodified. MPL-2.0 requires telling recipients where the source is: <https://github.com/pdeljanov/Symphonia> (tag `v0.5.5`). |
| `cssparser`, `selectors`, `dtoa-short`, `option-ext` (Tauri dependencies) | WebView/HTML utilities inside Tauri | MPL-2.0 | Used unmodified; source on crates.io. |
| [ICU4X](https://github.com/unicode-org/icu4x) crates (`icu_*`, `zerovec`, `yoke`, …) and `unicode-ident` | URL/Unicode handling | Unicode-3.0 | Copyright © Unicode, Inc. Include the Unicode licence text in the bundle. |
| [Tauri](https://tauri.app) (`tauri*`, `wry`, `tao`, `muda`) and `@tauri-apps/*` | App shell and IPC | MIT OR Apache-2.0 (`tao`: Apache-2.0) | Copyright (c) Tauri Programme within The Commons Conservancy. |
| [Svelte](https://svelte.dev) and SvelteKit runtime | UI, compiled into the frontend bundle | MIT | Copyright (c) Svelte contributors. |
| [NSIS](https://nsis.sourceforge.io) (stub embedded by the Tauri bundler and the setup payload) | Installer | zlib/libpng | Attribution appreciated, not required. |

## Licence bundle

`scripts/generate-licences.mjs` writes `app/src-tauri/licences/THIRD-PARTY-LICENSES.txt`
(git-ignored): the Koda FX licence, the attributions above, the licence texts of the Rust crates in
both binaries (`cargo about`, configured in `about.toml`) and of the npm packages compiled into
the UI. `scripts/build-setup.ps1` and `scripts/build-msix.ps1` run it, so the installer and the
Store package include the file, and **Settings › About › View third-party licences** opens it.
Builds made without those scripts (`tauri dev`, a bare `tauri build`) do not include it.

It needs `cargo install --locked cargo-about --features cli` and `npm ci` in `app/`. Run it on its
own with `node scripts/generate-licences.mjs`. The generator fails on a licence that `about.toml`
does not accept, and CI enforces the same allowlist with `cargo deny check` (`deny.toml`). A new
package that ends up in the frontend bundle but is a `devDependency` must be added to
`BUNDLED_DEV_PACKAGES` in the script.

## Rust crates shipped in `koda-fx` and `koda-fx-setup`

Runtime (normal) dependencies of the two shipped binaries. Build-only, dev-only and research-tool
dependencies are not listed: `criterion`, `ciborium`, `minijinja`, `winapi` (build), and
[`hidapi`](https://github.com/ruabmbua/hidapi-rs) (MIT; its bundled C library is used under the
BSD-style/original HIDAPI licence, not GPL-3.0), which only `tools/hid-monitor` uses.

336 crates (`cargo tree -p koda-fx -p koda-fx-setup -e normal --target x86_64-pc-windows-msvc`).

| Licence (SPDX) | Crates |
|---|---|
| MIT OR Apache-2.0 | `anyhow` 1.0.104, `array-init` 2.1.0, `arrayvec` 0.7.8, `base64` 0.23.1, `bitflags` 1.3.2, `bitflags` 2.13.2, `block-buffer` 0.10.4, `camino` 1.2.6, `cargo-platform` 0.1.9, `cfg-if` 1.0.5, `chacha20` 0.10.2, `const-random` 0.1.18, `const-random-macro` 0.1.16, `cookie` 0.18.3, `core_detect` 1.0.0, `cpufeatures` 0.2.17, `cpufeatures` 0.3.1, `crc32fast` 1.5.4, `crossbeam-channel` 0.5.17, `crossbeam-deque` 0.8.8, `crossbeam-epoch` 0.9.21, `crossbeam-utils` 0.8.23, `crypto-common` 0.1.7, `deep-filter-rt` 0.2.0, `deranged` 0.5.9, `digest` 0.10.7, `dirs` 7.0.0, `dirs-sys` 0.5.0, `displaydoc` 0.2.7, `dlv-list` 0.5.2, `downcast-rs` 2.0.2, `dtoa` 1.0.11, `dyn-clone` 1.0.20, `dyn-hash` 1.0.0, `easyfft` 0.4.2, `either` 1.19.0, `erased-serde` 0.4.11, `fdeflate` 0.3.7, `filetime` 0.2.30, `flate2` 1.1.10, `float-ord` 0.3.2, `form_urlencoded` 1.2.3, `generic_singleton` 0.5.3, `getrandom` 0.2.17, `getrandom` 0.3.4, `getrandom` 0.4.3, `glob` 0.3.4, `half` 2.7.1, `hashbrown` 0.12.3, `hashbrown` 0.14.5, `hashbrown` 0.16.1, `hashbrown` 0.17.1, `heck` 0.5.0, `html5ever` 0.39.0, `http` 1.5.0, `ident_case` 1.0.1, `idna` 1.1.0, `inventory` 0.3.25, `itertools` 0.15.0, `itoa` 1.0.18, `json-patch` 4.2.0, `jsonptr` 0.7.1, `keyboard-types` 0.7.0, `keyboard-types` 0.8.3, `lazy_static` 1.5.1, `libc` 0.2.191, `lock_api` 0.4.14, `log` 0.4.35, `maplit` 1.0.2, `markup5ever` 0.39.0, `matrixmultiply` 0.3.11, `memmap2` 0.9.12, `mime` 0.3.17, `ndarray` 0.17.2, `num-bigint` 0.4.8, `num-complex` 0.4.6, `num-conv` 0.2.2, `num-integer` 0.1.47, `num-rational` 0.4.2, `num-traits` 0.2.19, `once_cell` 1.21.4, `parking_lot` 0.12.5, `parking_lot_core` 0.9.12, `pastey` 0.2.3, `percent-encoding` 2.3.2, `png` 0.18.1, `powerfmt` 0.2.1, `primal-check` 0.3.4, `proc-macro2` 1.0.107, `quote` 1.0.47, `rand` 0.10.4, `rand_core` 0.10.1, `rand_distr` 0.6.0, `rapidhash` 4.5.1, `rawpointer` 0.2.1, `rayon` 1.12.0, `rayon-core` 1.13.0, `regex` 1.13.1, `regex-automata` 0.4.18, `regex-syntax` 0.8.11, `rtrb` 0.4.1, `rustfft` 6.4.1, `rustversion` 1.0.23, `scopeguard` 1.2.0, `semver` 1.0.28, `serde` 1.0.229, `serde-untagged` 0.1.9, `serde_core` 1.0.229, `serde_derive` 1.0.229, `serde_derive_internals` 0.29.1, `serde_json` 1.0.154, `serde_repr` 0.1.21, `serde_spanned` 1.1.2, `serde_with` 3.24.0, `serde_with_macros` 3.24.0, `serialize-to-javascript` 0.1.2, `serialize-to-javascript-impl` 0.1.2, `servo_arc` 0.4.3, `sha2` 0.10.9, `simdutf8` 0.1.5, `siphasher` 1.0.4, `smallvec` 1.16.4, `socket2` 0.6.5, `softbuffer` 0.4.8, `stable_deref_trait` 1.2.1, `strength_reduce` 0.2.4, `string-interner` 0.20.0, `string_cache` 0.9.0, `symlink` 0.1.0, `syn` 2.0.119, `syn` 3.0.9, `tar` 0.4.46, `tendril` 0.5.1, `thiserror` 2.0.21, `thiserror-impl` 2.0.21, `thread_local` 1.1.10, `time` 0.3.55, `time-core` 0.1.9, `time-macros` 0.2.32, `toml` 1.2.0+spec-1.1.0, `toml_datetime` 1.1.2+spec-1.1.0, `toml_parser` 1.1.5+spec-1.1.0, `toml_writer` 1.2.0+spec-1.1.0, `tract-core` 0.23.10, `tract-data` 0.23.10, `tract-extra` 0.23.10, `tract-hir` 0.23.10, `tract-linalg` 0.23.10, `tract-nnef` 0.23.10, `tract-onnx` 0.23.10, `tract-onnx-opl` 0.23.10, `tract-pulse` 0.23.10, `tract-pulse-opl` 0.23.10, `tract-transformers` 0.23.10, `transpose` 0.2.3, `tray-icon` 0.25.1, `typeid` 1.0.3, `typenum` 1.20.1, `unicode-segmentation` 1.13.3, `unicode-xid` 0.2.6, `url` 2.5.9, `web-time` 1.1.0, `web_atoms` 0.2.6, `windows` 0.62.2, `windows-collections` 0.3.2, `windows-core` 0.62.2, `windows-future` 0.3.2, `windows-implement` 0.60.2, `windows-interface` 0.59.3, `windows-link` 0.2.1, `windows-numerics` 0.3.1, `windows-registry` 0.6.1, `windows-result` 0.4.1, `windows-strings` 0.5.1, `windows-sys` 0.59.0, `windows-sys` 0.61.2, `windows-targets` 0.52.6, `windows-threading` 0.2.1, `windows-version` 0.1.7, `windows_x86_64_msvc` 0.52.6 |
| MIT | `auto-launch` 0.6.0, `bytes` 1.12.1, `cargo_metadata` 0.19.2, `cfb` 0.14.0, `crunchy` 0.2.4, `darling_core` 0.24.1, `darling_macro` 0.24.1, `darling` 0.24.1, `derive-new` 0.7.0, `derive_more-impl` 2.1.1, `derive_more` 2.1.1, `dom_query` 0.28.0, `extended` 0.1.0, `generic-array` 0.14.7, `ico` 0.6.0, `infer` 0.22.0, `libm` 0.2.16, `matchers` 0.2.0, `metrics` 0.24.6, `mio` 1.2.4, `new_debug_unreachable` 1.0.6, `nom-language` 0.1.0, `nom` 8.0.0, `open` 5.4.5, `ordered-multimap` 0.7.3, `os_info` 3.15.0, `phf_generator` 0.13.1, `phf_macros` 0.13.1, `phf_shared` 0.13.1, `phf` 0.13.1, `plist` 1.10.3, `precomputed-hash` 0.1.1, `quick-xml` 0.42.0, `realfft` 3.5.1, `rfd` 0.17.2, `rust-ini` 0.21.3, `schemars_derive` 0.8.22, `schemars` 0.8.22, `sharded-slab` 0.1.7, `simd-adler32` 0.3.10, `strsim` 0.11.1, `synstructure` 0.14.0, `tokio` 1.54.1, `tracing-appender` 0.2.5, `tracing-attributes` 0.1.31, `tracing-core` 0.1.36, `tracing-subscriber` 0.3.23, `tracing` 0.1.44, `urlpattern` 0.6.0, `webview2-com-macros` 0.8.1, `webview2-com-sys` 0.39.1, `webview2-com` 0.39.1, `winnow` 1.0.4, `zmij` 1.0.23 |
| Apache-2.0 OR MIT | `bit-set` 0.11.1, `bit-set` 0.8.0, `bit-vec` 0.10.2, `bit-vec` 0.8.0, `ctor` 1.0.13, `equivalent` 1.0.3, `fastrand` 2.5.0, `fnv` 1.0.7, `global-hotkey` 0.8.0, `idna_adapter` 1.2.2, `indexmap` 1.9.3, `indexmap` 2.14.2, `muda` 0.20.0, `multiversion_no_op` 1.0.0, `pin-project-lite` 0.2.17, `rustc-hash` 2.1.3, `tauri-codegen` 2.7.4, `tauri-macros` 2.7.4, `tauri-plugin-autostart` 2.7.0, `tauri-plugin-dialog` 2.8.4, `tauri-plugin-fs` 2.7.1, `tauri-plugin-global-shortcut` 2.4.1, `tauri-plugin-opener` 2.7.2, `tauri-plugin-single-instance` 2.5.5, `tauri-runtime-wry` 2.12.3, `tauri-runtime` 2.12.2, `tauri-utils` 2.10.2, `tauri` 2.12.5, `utf8_iter` 1.1.0, `utf_types` 1.0.0, `uuid` 1.29.0, `window-vibrancy` 0.8.1, `wry` 0.57.1 |
| Unicode-3.0 | `icu_collections` 2.4.0, `icu_locale_core` 2.4.0, `icu_normalizer_data` 2.4.0, `icu_normalizer` 2.4.0, `icu_properties_data` 2.4.0, `icu_properties` 2.4.0, `icu_provider` 2.4.0, `litemap` 0.8.3, `potential_utf` 0.1.6, `tinystr` 0.8.5, `writeable` 0.6.4, `yoke-derive` 0.8.4, `yoke` 0.8.4, `zerofrom-derive` 0.1.8, `zerofrom` 0.1.8, `zerotrie` 0.2.5, `zerovec-derive` 0.11.7, `zerovec` 0.11.9 |
| MPL-2.0 | `cssparser-macros` 0.7.1, `cssparser` 0.37.0, `dtoa-short` 0.3.5, `option-ext` 0.2.0, `selectors` 0.38.0, `symphonia-bundle-flac` 0.5.5, `symphonia-bundle-mp3` 0.5.5, `symphonia-codec-pcm` 0.5.5, `symphonia-codec-vorbis` 0.5.5, `symphonia-core` 0.5.5, `symphonia-format-ogg` 0.5.5, `symphonia-format-riff` 0.5.5, `symphonia-metadata` 0.5.5, `symphonia-utils-xiph` 0.5.5, `symphonia` 0.5.5 |
| Unlicense OR MIT | `aho-corasick` 1.1.5, `byteorder` 1.5.0, `memchr` 2.8.3, `same-file` 1.0.6, `walkdir` 2.5.0, `winapi-util` 0.1.11 |
| Apache-2.0 | `prost-derive` 0.14.6, `prost` 0.14.6, `tao` 0.37.2 |
| BSD-3-Clause | `alloc-no-stdlib` 3.0.0, `alloc-stdlib` 0.3.0, `nnnoiseless` 0.5.2, `sonora-aec3` 0.3.0, `sonora-agc2` 0.3.0, `sonora-common-audio` 0.3.0, `sonora-fft` 0.3.0, `sonora-ns` 0.3.0, `sonora-simd` 0.3.0, `sonora` 0.3.0 |
| BSD-2-Clause OR Apache-2.0 OR MIT | `zerocopy-derive` 0.8.63, `zerocopy` 0.8.63 |
| MIT OR Zlib OR Apache-2.0 | `miniz_oxide` 0.8.9, `miniz_oxide` 0.9.1 |
| Zlib | `foldhash` 0.2.0 |
| Zlib OR Apache-2.0 OR MIT | `bytemuck_derive` 1.12.1, `bytemuck` 1.25.2 |
| (Apache-2.0 OR MIT) AND BSD-3-Clause | `encoding_rs` 0.8.44 |
| (MIT OR Apache-2.0) AND Unicode-3.0 | `unicode-ident` 1.0.27 |
| 0BSD OR MIT OR Apache-2.0 | `adler2` 2.0.1 |
| Apache-2.0 AND MIT | `dpi` 0.1.2 |
| BSD-3-Clause AND MIT | `brotli` 9.1.1 |
| BSD-3-Clause OR MIT | `brotli-decompressor` 6.2.0 |
| BlueOak-1.0.0 OR MIT OR Apache-2.0 | `anymap3` 1.1.0 |
| CC0-1.0 | `tiny-keccak` 2.0.2 |
| CC0-1.0 OR MIT-0 OR Apache-2.0 | `dunce` 1.0.5 |
| MIT OR Apache-2.0 OR Zlib | `raw-window-handle` 0.6.2 |

## npm packages

| Package | Shipped? | Licence |
|---|---|---|
| `@tauri-apps/api`, `@tauri-apps/plugin-opener` | Yes (frontend bundle) | Apache-2.0 OR MIT |
| `svelte`, `@sveltejs/kit` (runtime parts) | Yes (compiled into the bundle) | MIT |
| `vite`, `rolldown`, `@sveltejs/vite-plugin-svelte`, `@sveltejs/adapter-static`, `svelte-check`, `@jridgewell/*`, `picocolors` (ISC), `source-map-js` (BSD-3-Clause), `aria-query` / `axobject-query` / `detect-libc` / `typescript` (Apache-2.0), `@tauri-apps/cli` (Apache-2.0 OR MIT) and the rest of the 96 lockfile entries | No (build tooling) | MIT unless noted |
| `lightningcss` | No (build tooling) | MPL-2.0 |

## Bundled assets

| Asset | Origin | Licence |
|---|---|---|
| App icon (`app/src-tauri/icons/*`, `app/static/favicon.png`), generated from `icons/source.svg` | Original work for this project (commits `aa44248`, `9803567`) | MIT (this repo) |
| Installer bitmaps (`app/src-tauri/installer/*.bmp`) | Generated from the app icon by `installer/make_images.py` | MIT (this repo) |
| Test fixtures `crates/soundboard/tests/fixtures/tone.{mp3,ogg,flac}` | 0.1 s 440 Hz sine tones generated for this project (see below), test-only, not shipped | MIT (this repo) |
| Fonts | None bundled. The UI uses Windows system fonts (Bahnschrift, Segoe UI, Cascadia Mono, Consolas) by name | Not redistributed |
| Impulse responses, soundboard sounds, voice models | None bundled; the user imports their own files | User's responsibility |
| UI icons | Inline SVG drawn in the Svelte components | MIT (this repo) |

The test fixtures were generated with ffmpeg's synthetic `sine` source, run for each of `mp3`,
`ogg` and `flac` from the fixtures folder (no third-party audio involved):

```sh
ffmpeg -f lavfi -i "sine=frequency=440:sample_rate=44100:duration=0.1" -ac 1 -map_metadata -1 -fflags +bitexact -flags:a +bitexact tone.<ext>
```

## External software the app uses but does not bundle

| Software | How | Notes |
|---|---|---|
| [VB-Audio VB-Cable](https://vb-audio.com/Cable/) | The user downloads and installs it; the app opens the official page and runs the installer the user picked | Donationware; redistribution requires a licence from VB-Audio, so it must never be bundled in the installer or Store package. |
| Microsoft Edge WebView2 Runtime | Installed by the Microsoft bootstrapper when missing | Microsoft software licence terms. |

## Items to review before public or Store release

1. **Licence bundle for binaries. Done:** see [Licence bundle](#licence-bundle).
2. **Future voice AI (Phase 8 RVC).** Nothing is bundled today. The research used HuBERT base and
   RMVPE from `lj1995/VoiceConversionWebUI` and a community voice model of a fictional character.
   Before shipping RVC: confirm the licence of each base model (and that HuBERT/ContentVec weights
   allow redistribution), download them at runtime instead of bundling if in doubt, and never ship
   voice models that imitate real people or copyrighted characters; users bring their own. If
   ONNX Runtime with DirectML is added, record `onnxruntime` (MIT) and `DirectML.dll` (Microsoft
   redistributable licence) here.
## Trademarks

Fifine and K688, Elgato and Wave Link, VB-Audio and VB-Cable, Discord, Microsoft, Windows and
DirectML are trademarks of their respective owners. They are named only to describe compatibility;
Koda FX is not affiliated with or endorsed by them.
