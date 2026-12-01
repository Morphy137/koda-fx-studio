# Microsoft Store distribution — Koda FX

How Koda FX is packaged for the Microsoft Store, why, and what the maintainer does by hand. The
installer build (`docs/installer.md`) keeps working unchanged next to it.

## 1. Decision: MSIX

Koda FX ships to the Store as an **MSIX package** (full-trust Win32 app), not as an MSI/EXE
submission.

| | MSIX (chosen) | MSI/EXE submission |
|---|---|---|
| Signing | The Store re-signs the package; no certificate to buy [^req-msix] | Every PE file signed with a certificate from a CA in the Microsoft Trusted Root Program [^req-msi] |
| Updates | Upload a new version; the Store updates installed copies automatically | The app must update itself; each version needs a new, versioned download URL hosted by the developer [^req-msi] |
| Install | Clean install/uninstall, no admin | Must install silently, no UI [^req-msi] |
| Data on uninstall | Removed with the package [^behind] | Left behind unless the uninstaller removes it |

The project wants Store-delivered updates without buying a certificate or hosting binaries, so
MSIX is the only option that fits. The installer build stays the way to distribute outside the
Store (GitHub releases).

### Feasibility, feature by feature

| Feature | In the MSIX build | Notes |
|---|---|---|
| Full-trust Win32 (Tauri) | `rescap:runFullTrust` + `EntryPoint="Windows.FullTrustApplication"` | Restricted capability: justify it in the submission [^caps] |
| Microphone capture (WASAPI shared) | `DeviceCapability microphone` | Koda FX appears in Settings › Privacy › Microphone as its own entry; it must cope with access being off [^caps] |
| Exclusive-mode output to `CABLE Input` | Unchanged | No capability involved for full-trust apps |
| Stream Safe (process loopback) | Unchanged | `ActivateAudioInterfaceAsync` works from full-trust processes |
| K688 HID (read-only) | Unchanged | Optional hardware feature |
| Guided VB-Cable install (elevated, VB-Audio's installer) | Unchanged | The pack is still extracted to `%TEMP%`: measured on Windows build 26100, a packaged process's `%TEMP%` writes land in the real folder (unlike `%LOCALAPPDATA%`, see below), so VB-Audio's elevated installer, which runs outside the package, finds them. See risks in §6 |
| Restart Windows after the driver install | Unchanged | Always asked, never automatic (policy 10.2.8 [^policies]) |
| Start with Windows | `desktop:StartupTask` (`TaskId="KodaFXStartup"`) | A `Run` value written from the package would be private to it; the startup task replaces it [^startup] |
| Settings, presets (`%APPDATA%\KodaFX`) | Unchanged path | New files are redirected to the package's private copy; the app reads its own writes. Existing files from an installer install are read and modified in place [^behind] |
| Logs | `%LOCALAPPDATA%\Packages\<family>\LocalState\logs` | Moved so "Open logs folder" opens a real path in File Explorer. Measured: a packaged write to `%LOCALAPPDATA%\x` lands in `Packages\<family>\LocalCache\Local\x`, invisible to Explorer at the original path |
| Single instance, tray, global shortcuts | Unchanged | |
| WebView2 | Not bundled | Part of Windows 11 and of supported Windows 10 builds; MSIX cannot install it |
| VC++ runtime | Not needed | The CRT is linked statically (see `docs/installer.md`) |
| File associations | None | Koda FX opens no file types |
| Uninstall | Windows removes the package, its startup task and its private data | The NSIS hooks do not apply |

## 2. Packaged vs installer builds

Same executable (`koda-fx.exe`, same Cargo features), two wrappers:

```
                         ┌─ npm run tauri build ──► NSIS installer ─► Koda FX Setup (GitHub)
app (Tauri, Rust + UI) ──┤
                         └─ tauri build --no-bundle ─► scripts/build-msix.ps1 ─► .msix / .msixupload (Store)
```

The executable decides at run time, with `GetCurrentPackageFullName`, whether it has package
identity (`fs_system_setup::packaging`, re-exported as `fs_core_service::packaging`). With
identity it:

- turns "Start with Windows" on/off through `Windows.ApplicationModel.StartupTask` and never
  touches the `Run` key; a startup-task launch is recognised through
  `AppInstance.GetActivatedEventArgs` (`ActivationKind::StartupTask`) and starts hidden in the
  tray, like `--autostart` does for the installer build. If the user disabled the task in Task
  Manager, Koda FX cannot re-enable it and says so;
- writes logs to the package's `LocalState\logs`.

Everything else is identical. Installer-only pieces are inert in the package: the NSIS hooks,
the `--quit` argument (used by Koda FX Setup) and `setup-handoff.json` (only Koda FX Setup
writes it).

Files:

| Path | Role |
|---|---|
| `packaging/msix/AppxManifest.xml` | Manifest template (`{{TOKENS}}` filled by the script) |
| `packaging/msix/identity.json` | Package identity: local-test placeholders until Partner Center values are filled in |
| `scripts/build-msix.ps1` | Release build, layout, logos, `resources.pri`, `.msix`, `.msixupload` |
| `scripts/new-msix-test-cert.ps1` | Self-signed certificate for local sideload tests only |
| `crates/system-setup/src/packaging.rs` | Identity detection, startup task, logs folder |

Do not install both builds at once: they would both offer "Start with Windows" and both
register the global shortcuts. Uninstall the installer build before installing from the Store
(settings in `%APPDATA%\KodaFX` are kept and picked up by the Store build).

## 3. Building

Requirements: the Windows SDK (MakeAppx, MakePri, SignTool; `winget install
Microsoft.WindowsSDK.10.0.26100`), Node + `npm ci` in `app/`, the Rust toolchain.

```powershell
./scripts/build-msix.ps1                 # app release build + package (~30 min from scratch)
./scripts/build-msix.ps1 -SkipApp        # reuse target/release/koda-fx.exe
./scripts/build-msix.ps1 -Version 1.0.1  # override the version (default: tauri.conf.json)
```

Outputs in `target/release/bundle/msix/`:

- `KodaFX_<version>_x64.msix` — the package.
- `KodaFX_<version>_x64.msixupload` — the package plus `koda-fx.pdb` as an `.appxsym`, so
  Partner Center can symbolise crash reports. **Upload this one.**

Version rules [^req-msix]: `major.minor.patch.0`; the fourth number is reserved for the Store and
the first must not be 0. The app is `0.1.0` today: bump it to `1.0.0` (in
`app/src-tauri/tauri.conf.json` and the workspace `Cargo.toml`) before the first upload. The
script warns, but still builds, for local tests.

Logos are drawn from `app/src-tauri/icons/icon.png` (512 px) at scales 100–400 and target sizes
16–256 (plated and unplated), indexed by `resources.pri`, so tiles, Start and the taskbar stay
sharp.

Microsoft's `winapp` CLI (preview) can also generate manifests, assets and
packages [^winapp]; the Windows SDK tools are used instead because they are stable, already
installed with Visual Studio and need no new dependency.

## 4. Testing locally (sideload)

Option A — Developer Mode, no certificate (fastest). Settings › System › For developers ›
Developer Mode on, then:

```powershell
./scripts/build-msix.ps1 -SkipApp
Add-AppxPackage -Register target/release/msix/layout/AppxManifest.xml
```

Option B — install the real `.msix` (closest to the Store), with a test certificate:

```powershell
./scripts/new-msix-test-cert.ps1
# Once, in an elevated PowerShell: trust the test certificate on this machine
Import-Certificate -FilePath target/msix-test-cert/KodaFX-LocalTest.cer -CertStoreLocation Cert:\LocalMachine\TrustedPeople
./scripts/build-msix.ps1 -SkipApp -CertificatePath target/msix-test-cert/KodaFX-LocalTest.pfx
Add-AppxPackage target/release/bundle/msix/KodaFX_<version>_x64.msix
```

The certificate's subject must equal `publisher` in `identity.json`. It is for **local package
tests only**: never use it to sign drivers or anything else, never upload a package signed with
it.

What to check: Koda FX in Start; microphone prompt/entry in Settings › Privacy › Microphone;
engine start (VB-Cable output in exclusive mode); Stream Safe; "Start with Windows" on → listed
in Task Manager › Startup apps → sign out/in starts hidden in the tray; "Open logs folder"; the
first-run VB-Cable flow on a machine without the driver; uninstall from Settings › Apps.

Clean-up:

```powershell
Get-AppxPackage *KodaFX* | Remove-AppxPackage
# Elevated: remove the test certificate from both stores
Get-ChildItem Cert:\LocalMachine\TrustedPeople, Cert:\CurrentUser\My | Where-Object FriendlyName -eq "Koda FX MSIX local test" | Remove-Item
```

Also run the **Windows App Certification Kit** on the `.msix` before uploading (Start › Windows
App Cert Kit, installed with the SDK) [^req-msix].

## 5. Publishing — step by step for the maintainer

1. **Partner Center account.** Sign up as an *Individual* developer at
   <https://storedeveloper.microsoft.com>. There is no registration fee; identity is verified
   with a government ID and a selfie [^account]. An individual account cannot be converted to a
   company account later.
2. **Reserve the name** "Koda FX" (Apps and games › New product › MSIX or PWA app). A reservation
   lapses after three months without a submission [^reserve]. Never use "Fifine" (a trademark of
   another company) in the product name, listing title or keywords; mentioning that the app
   works with any microphone is fine.
3. **Fill the identity.** Product management › Product identity shows `Package/Identity/Name`,
   `Package/Identity/Publisher` (`CN=...`) and `Package/Properties/PublisherDisplayName`. Copy
   them, exactly and case-sensitively, into `packaging/msix/identity.json`
   (`identityName`, `publisher`, `publisherDisplayName`) and commit.
4. **Bump the version** to `1.0.0` (see §3) and build: `./scripts/build-msix.ps1`.
5. **Test** the package as in §4 (sideload with a certificate whose subject is the *new*
   publisher; re-run `new-msix-test-cert.ps1`) and run the App Certification Kit.
6. **Privacy policy URL.** Publish `docs/privacy-policy.md` with GitHub Pages (repository
   Settings › Pages › Deploy from branch `main`, folder `/docs`). The URL becomes
   `https://morphy137.github.io/koda-fx-studio/privacy-policy/`. A privacy policy is mandatory
   for Win32 apps [^policies].
7. **Create the submission:**
   - *Pricing and availability*: free; markets: all.
   - *Properties*: category **Music** (or **Utilities & tools**); privacy policy URL from step 6
     (mandatory even though nothing leaves the device); system requirements from §7.
   - *Age ratings*: complete the IARC questionnaire honestly (no violence, no user-to-user
     communication inside the app, no purchases) — expect the lowest rating [^policies].
   - *Packages*: upload the `.msixupload`. Device family: Windows 10/11 Desktop.
   - *Store listings*: English (United States) and Spanish (Spain/Latin America) from §7.
   - *Submission options › Restricted capabilities*: justify `runFullTrust` — text in §6.
   - *Notes for certification*: the VB-Cable disclosure in §6.
8. **Submit.** Certification usually takes a few business days; restricted-capability reviews can
   add more. Answer any certification report and resubmit.

### Updating

1. Bump the version (`tauri.conf.json` and `Cargo.toml`), e.g. `1.0.0` → `1.1.0`. Every upload
   must be higher than the previous one.
2. `./scripts/build-msix.ps1`, test (§4).
3. Partner Center › Koda FX › *Update* submission › Packages: remove the old package, upload the
   new `.msixupload`, update the "What's new" text, submit.
4. After certification the Store pushes the update to installed copies automatically (users do
   not reinstall; settings are kept across updates [^behind]).

## 6. Certification notes and risks

**Text for "Restricted capabilities" (runFullTrust):**

> Koda FX is a Win32 desktop app (Tauri/Rust) that processes the user's microphone in real time
> with low-latency WASAPI (exclusive mode to the output device, per-process loopback capture for
> its streaming mode), registers global keyboard shortcuts and a notification-area icon. These
> Win32 APIs require a full-trust process.

**Text for "Notes for certification" (driver dependency):**

> Koda FX sends the processed voice to other apps (Discord, OBS, games) through the VB-Cable
> virtual audio device by VB-Audio Software (https://vb-audio.com/Cable/), a free, signed
> third-party driver. Koda FX does not include, download or redistribute the driver. On first
> run, if the driver is missing, Koda FX explains why it is needed and links to VB-Audio's page;
> after the user downloads it, Koda FX can open VB-Audio's own installer, which asks for
> administrator approval (UAC) and may require a restart (asked, never automatic). Without the
> driver the app still opens and processes the microphone, but its output to other apps needs
> the virtual device. The dependency is disclosed at the beginning of the Store description.
> To test: install VB-Cable from the link above (or the app's first-run guide), restart, open
> Koda FX, pick a microphone; the processed voice appears on "CABLE Output" in Windows Sound
> settings.

Risks, highest first:

1. **Driver dependency (policy 10.2.4).** "Generally, dependency on non-Microsoft provided
   drivers or NT services is not allowed but may be considered case by case for WHCP certified
   drivers" [^policies]. VB-Cable is a signed driver; whether it counts as WHCP-certified is
   VB-Audio's information. This is the most likely rejection reason and applies equally to an
   MSI/EXE submission. Mitigations: full disclosure (above); describe VB-Cable as optional
   output in the listing; ship a monitoring-only mode so the app works fully without the driver
   (today the engine needs a voice output — noted in the 9.1 session log — choosing another
   output device in *Device* works). If rejected, the fallback is the GitHub installer build.
2. **Elevation (desktop-to-UWP guidance).** Apps "that require elevation for any part of their
   functionality" are not accepted [^prepare]. Koda FX itself never elevates; the UAC prompt
   belongs to VB-Audio's installer, launched only when the user clicks *Install*. Explain this in
   the notes if asked. If the reviewer objects, a Store-only variant of the first-run step can
   just open VB-Audio's page and wait for the driver to appear (the detection already exists).
3. **Secondary software (policy 10.2.3).** Offering to install software not developed by you is
   allowed only when it enhances the product; VB-Cable is required for the main feature, and
   the app never installs it silently.
4. **Per-app output routing.** Changing another app's default audio device uses an undocumented
   Windows interface (as EarTrumpet does). It is user-initiated (policy 10.2.8 consent) and
   only used on request.
5. **Name/trademark.** "Koda FX" only; no "Fifine" in the title, description keywords or
   screenshots' captions beyond saying it works with any microphone (the K688 profile is a
   detail, not a selling point in the listing).
6. **WebView2 missing** on very old Windows 10 builds: the app cannot start. Minimum OS is set to
   Windows 10 2004 (19041), where Windows Update installs WebView2.
7. **Licence notices.** The package copies `LICENSE` and `THIRD_PARTY_NOTICES.md` from the
   repository root when present; check both are in the layout before uploading.

## 7. Store listing draft

Screenshots (1920×1080 PNG, 4–8). The README captures in `docs/screenshots/v0.3.2/` are 1266×793, so retake them at 1920×1080 for the Store:

1. Mixer with the voice chain running (meters active).
2. Voice FX / characters.
3. Soundboard.
4. Stream Safe.
5. First-run guide (VB-Cable step) — shows the dependency honestly.
6. Settings (shortcuts, start with Windows, per-app profiles).

Store logo: 300×300 and 1:1 box art 1080×1080 / 2160×2160 from `icons/source.svg`.

System requirements: Windows 10 version 2004 (build 19041) or later, x64; a microphone;
headphones recommended; VB-Cable virtual audio driver (free, from VB-Audio) to send the
processed voice to other apps; 4 GB RAM; a CPU with SSE4.1/AVX2 recommended for the
high-quality noise suppression.

### English (United States)

**Title:** Koda FX

**Short description:** Real-time voice processing, voice effects and soundboard for any
microphone.

**Description:**

> Requires the free VB-Cable virtual audio driver by VB-Audio Software (not included) to send
> your processed voice to other apps. Koda FX guides you through installing it.
>
> Koda FX turns any USB or analogue microphone into a clean, broadcast-ready voice for Discord,
> OBS, games and calls. Everything runs locally on your PC in real time, with low latency.
>
> • Noise suppression, including a high-quality AI model that runs on your PC
> • Noise gate, equaliser, compressor, de-esser and limiter, with presets
> • Voice effects and characters, plus reverb with your own impulse responses
> • Soundboard mixed into your microphone, with hotkeys
> • Stream Safe: keep your own voice out of what you share on stream
> • Per-app profiles: switch presets automatically when a game or app opens
> • Push-to-talk and global shortcuts, tray icon, start with Windows
> • Hear yourself on your headphones while you tune your voice
> • No account, no telemetry, nothing leaves your computer

**Features (one per line):** Real-time noise suppression · Voice effects and characters ·
Soundboard with hotkeys · EQ, compressor, gate and limiter · Stream Safe for streamers ·
Per-app profiles · Start with Windows in the tray · Works with any microphone

**What's new (1.0.0):** First Store release.

**Keywords:** microphone, voice, noise suppression, voice changer, soundboard, streaming,
Discord, OBS

**Privacy policy URL:** https://morphy137.github.io/koda-fx-studio/privacy-policy/

**Privacy statement (short):** Koda FX processes your microphone only on your computer. It does
not record, store or send audio or personal data, has no telemetry and makes no network
connections.

### Español

**Título:** Koda FX

**Descripción breve:** Procesamiento de voz en tiempo real, efectos de voz y soundboard para
cualquier micrófono.

**Descripción:**

> Requiere el controlador de audio virtual gratuito VB-Cable de VB-Audio Software (no incluido)
> para enviar tu voz procesada a otras aplicaciones. Koda FX te guía para instalarlo.
>
> Koda FX convierte cualquier micrófono USB o analógico en una voz limpia y lista para emitir
> en Discord, OBS, juegos y llamadas. Todo se ejecuta en tu PC, en tiempo real y con baja
> latencia.
>
> • Supresión de ruido, incluido un modelo de IA de alta calidad que corre en tu PC
> • Puerta de ruido, ecualizador, compresor, de-esser y limitador, con presets
> • Efectos de voz y personajes, y reverberación con tus propias respuestas al impulso
> • Soundboard mezclado con tu micrófono, con atajos
> • Stream Safe: tu propia voz no se duplica en lo que compartes en directo
> • Perfiles por app: cambia de preset automáticamente al abrir un juego o una aplicación
> • Pulsar para hablar y atajos globales, icono en la bandeja, inicio con Windows
> • Escúchate en los auriculares mientras ajustas tu voz
> • Sin cuenta ni telemetría; nada sale de tu equipo

**Características:** Supresión de ruido en tiempo real · Efectos de voz y personajes ·
Soundboard con atajos · Ecualizador, compresor, puerta y limitador · Stream Safe para
streamers · Perfiles por app · Inicio con Windows en la bandeja · Funciona con cualquier
micrófono

**Novedades (1.0.0):** Primera versión en Microsoft Store.

**Palabras clave:** micrófono, voz, supresión de ruido, cambiador de voz, soundboard, streaming,
Discord, OBS

**URL de la política de privacidad:** https://morphy137.github.io/koda-fx-studio/privacy-policy/

**Declaración de privacidad (breve):** Koda FX procesa tu micrófono solo en tu equipo. No graba,
guarda ni envía audio ni datos personales, no tiene telemetría y no se conecta a la red.

**Requisitos del sistema:** Windows 10 versión 2004 (compilación 19041) o posterior, x64; un
micrófono; auriculares recomendados; controlador de audio virtual VB-Cable (gratuito, de
VB-Audio) para enviar la voz procesada a otras aplicaciones; 4 GB de RAM.

## Sources

[^req-msix]: MSIX app package requirements —
    <https://learn.microsoft.com/en-us/windows/apps/publish/publish-your-app/msix/app-package-requirements>
[^req-msi]: MSI/EXE app package requirements —
    <https://learn.microsoft.com/en-us/windows/apps/publish/publish-your-app/msi/app-package-requirements>
[^behind]: Understanding how packaged desktop apps run on Windows —
    <https://learn.microsoft.com/en-us/windows/msix/desktop/desktop-to-uwp-behind-the-scenes>
[^caps]: App capability declarations —
    <https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/app-capability-declarations>
[^startup]: `StartupTask` class and `desktop:StartupTask` element —
    <https://learn.microsoft.com/en-us/uwp/api/windows.applicationmodel.startuptask>,
    <https://learn.microsoft.com/en-us/uwp/schemas/appxpackage/uapmanifestschema/element-desktop-startuptask>
[^policies]: Microsoft Store Policies (v7.20, 10.1.1, 10.2.3, 10.2.4, 10.2.8, 10.5.1, 11.11) —
    <https://learn.microsoft.com/en-us/windows/apps/publish/store-policies>
[^prepare]: Prepare to package a desktop application —
    <https://learn.microsoft.com/en-us/windows/msix/desktop/desktop-to-uwp-prepare>
[^account]: Open a developer account —
    <https://learn.microsoft.com/en-us/windows/apps/publish/partner-center/open-a-developer-account>
[^reserve]: Reserve your app's name —
    <https://learn.microsoft.com/en-us/windows/apps/publish/publish-your-app/msix/reserve-your-apps-name>
[^winapp]: WinApp CLI — <https://learn.microsoft.com/en-us/windows/apps/dev-tools/winapp-cli/>
