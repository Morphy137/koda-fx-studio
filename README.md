# Koda FX

**English** · [Español](README.es.md)

**Make your microphone sound great in every app.** Koda FX cleans up your voice, adds fun voice effects and plays sounds from a soundboard, then hands the result to Discord, OBS, Zoom, your games or any other app as a virtual microphone.

![Koda FX home screen](docs/screenshots/v0.3.2/06-home.png)

Koda FX is a free Windows app for people who talk into a microphone: gamers, streamers, podcasters, people who spend the day in calls, or anyone who wants to sound better without learning audio software. It works with **any microphone**. The Fifine K688 gets a few extras (see [Features](#features)), but it is not required.

> Koda FX is an independent project. It is not affiliated with or endorsed by Fifine, VB-Audio, Discord or Microsoft. Product names are trademarks of their owners.

## Contents

- [Features](#features)
- [How it works](#how-it-works)
- [Requirements](#requirements)
- [Install and first run](#install-and-first-run)
- [Use it in Discord, OBS, games and other apps](#use-it-in-discord-obs-games-and-other-apps)
- [Stream Safe](#stream-safe)
- [Privacy](#privacy)
- [Troubleshooting](#troubleshooting)
- [Uninstall](#uninstall)
- [For developers](#for-developers)
- [License](#license)

## Features

**Clean voice.** One click on a preset (Natural, Podcast, Broadcast, Gaming, Warm) and your voice goes through a full studio chain: noise removal (including a high-quality AI-based noise remover that runs on your computer), a noise gate that keeps the mic quiet between sentences, an equalizer, a compressor that evens out loud and soft parts, a de-esser for harsh "s" sounds and a limiter that prevents clipping. You can open any step and fine-tune it, or just leave the presets alone.

![Voice chain with the equalizer open](docs/screenshots/v0.3.2/08-voice-equalizer.png)

**Voice effects.** Turn into a robot, a giant, a chipmunk, a demon, a radio host and more with ready-made character voices, or build your own from a catalog of 25 effects (auto-tune, harmonizer, reverb, 8D audio, vintage tape, walkie-talkie, 8-bit synth, a "bleep" censor and others). Every effect has a short description and you can listen before adding it.

| Character voices | Effects catalog |
| --- | --- |
| ![Character voices and the effect chain](docs/screenshots/v0.3.2/09-effects-characters.png) | ![Effects catalog](docs/screenshots/v0.3.2/10-effects-catalog.png) |

**Soundboard.** Drop in WAV, MP3, OGG or FLAC files and play them into your calls and streams with a click or a keyboard shortcut. You choose how loud they are for your audience and for your own headphones, and Koda FX can lower your voice automatically while a sound plays.

![Soundboard](docs/screenshots/v0.3.2/11-soundboard.png)

**Stream Safe.** Share your screen with sound without echo or a doubled voice. See [Stream Safe](#stream-safe) below.

**Made for everyday use.**
- **Per-app profiles:** switch preset automatically when a game or app opens, and switch back when it closes.
- **Global shortcuts:** mute, change preset or voice and play sounds without leaving your game.
- **Hear yourself:** optional monitoring in your headphones, so you can tune your sound by ear.
- **Starts with Windows** (optional) and lives in the system tray.
- **Themes and accent colors**, English and Spanish interface.

![Settings with the themes](docs/screenshots/v0.3.2/14-settings-look.png)

**Fifine K688 extras (optional).** If you own a Fifine K688, Koda FX recognizes it, uses the right settings for it and shows when its touch-mute button is on. Every other microphone gets the same audio features.

## How it works

Koda FX sits between your microphone and your apps. It listens to your real microphone, processes your voice, and sends the result to a free virtual audio cable called **VB-Cable**. To your apps, VB-Cable looks like one more microphone, named **CABLE Output**. You pick it as the microphone in each app, and they hear your processed voice.

```mermaid
flowchart LR
    mic["🎙️ Your microphone"] --> koda["Koda FX<br/>clean voice · effects · soundboard"]
    koda --> cable["VB-Cable<br/>virtual microphone<br/><b>CABLE Output</b>"]
    cable --> apps["Discord · OBS · games<br/>Zoom · any app"]
    koda -. optional .-> phones["🎧 Your headphones<br/>(to hear yourself)"]
```

Your real microphone stays available to other apps, and your headphones keep working as usual.

## Requirements

- **Windows 10** (version 2004 or later) or **Windows 11**, 64-bit.
- **Any microphone**: USB, headset, webcam mic or an audio interface.
- **VB-Cable**, a free virtual audio cable by VB-Audio. It is a small, **digitally signed** audio driver, so it works with games protected by anti-cheat systems. Koda FX does **not** include it: you download it yourself from [VB-Audio's official page](https://vb-audio.com/Cable/), and the first-run guide opens that page, finds the file in your Downloads folder, checks its signature and installs it for you. Windows asks for permission, and may ask you to restart.
- WebView2, which is already part of Windows 11 and up-to-date Windows 10. The installer adds it if it is missing.

## Install and first run

1. **Download and run `Koda FX Setup`.** It installs only for your Windows user, so it does not need administrator rights.

   | Welcome | Done |
   | --- | --- |
   | ![Koda FX Setup welcome screen](docs/screenshots/v0.3.2/installer-01-welcome.png) | ![Koda FX Setup finished](docs/screenshots/v0.3.2/installer-05-finish.png) |

   > **Windows SmartScreen:** the installer is not code-signed yet, so Windows may show "Windows protected your PC". Click **More info**, then **Run anyway**. Only do this with a copy you downloaded from this project.

2. **Follow the first-run guide.** When Koda FX opens for the first time, it checks what it needs and walks you through it:
   - **Check:** looks for VB-Cable, your microphone and your headphones or speakers. If VB-Cable is missing, it guides you through the download and installation (and the restart, if Windows asks for one; Koda FX picks up where you left off).
   - **Quick setup:** pick your microphone (say something and watch the meter), tell it about your room, choose a starting sound and see how to set up your apps.
   - **Tour:** a short guided tour of the main screens.

   ![First-run guide: picking the microphone](docs/screenshots/v0.3.2/01-first-run-microphone.png)

   You can skip the guide or leave it for later. Run it again any time from **Settings › About › Run setup again**.

## Use it in Discord, OBS, games and other apps

The steps are the same in almost every app:

1. Open the app's **voice**, **audio** or **microphone** settings.
2. Set the **input device** (microphone) to **CABLE Output (VB-Audio Virtual Cable)**.
3. If the app has an automatic input sensitivity option, turn it off and set the sensitivity low: Koda FX's noise gate already handles it.
4. Turn off the app's own **noise suppression**, **echo cancellation** and **automatic gain control** where it has them. Koda FX already does that work (including echo cancellation, see below), and doing it twice makes your voice sound worse.
5. Leave the app's **output** (speakers or headphones) as it is.

A few pointers:
- **Discord:** User Settings › Voice & Video › Input Device.
- **OBS Studio:** add an *Audio Input Capture* source with **CABLE Output** as its device (and turn off your raw microphone source, so your voice is not recorded twice).
- **Echo:** if people in a call hear themselves through your microphone, it is coming back from your speakers or headphones. Koda FX's **Echo cancellation** (on in the Natural, Gaming, Broadcast and Warm presets) listens to what your PC plays and removes it from your voice; it never removes Koda FX's own monitor or soundboard. **Headphones** avoid echo altogether, so with headphones you can turn it off. With speakers, keep it on and try the **High** strength only if some echo still gets through.
- **Games:** most use the Windows default microphone. Either pick **CABLE Output** in the game's audio settings or, if the game has no option, set **CABLE Output** as the default recording device in Windows sound settings.

## Stream Safe

When you share your screen with sound (for example in Discord), the call can pick up more than you want: your own voice coming back as an echo, sounds played twice, or the whole desktop audio.

Koda FX avoids this by design: it sends your voice to the virtual cable in a way that screen sharing does not pick up, so people don't hear you twice.

On top of that, the **Stream Safe** screen checks your Windows audio setup and explains, in plain words, anything that could still put unwanted audio into your stream and how to fix it. It also lists which apps are playing sound and where. It never changes Windows settings on its own. Turn on **Stream mode** while you share your screen: Koda FX mutes its own monitoring, so your headphones can't leak your voice back into the share.

![Stream Safe with Stream mode on](docs/screenshots/v0.3.2/12-stream-safe.png)

## Privacy

- Everything happens **on your computer**. Your voice is processed locally, including the AI-based noise remover.
- Koda FX has **no account, no telemetry and no ads**. It does not send your audio, your settings or your logs anywhere.
- Logs stay on your PC (`%LOCALAPPDATA%\KodaFX\logs`) and are only for troubleshooting. **Settings › About** can open the logs folder or copy a diagnostic report to your clipboard, with your Windows user folder hidden, if you want to share it yourself.
- Your settings, presets, voices and sounds are saved in `%APPDATA%\KodaFX`.

## Troubleshooting

**My apps don't hear anything.**
Check that Koda FX shows **Running** and **Cable ready** on the Home screen, that the app's input device is **CABLE Output (VB-Audio Virtual Cable)**, and that Koda FX is not muted (the top bar shows **Live**, not **Muted**). Also check that your microphone is not muted in Windows sound settings.

**Koda FX says a restart is pending after installing VB-Cable.**
Windows activates the new driver after a restart. Click **Restart now** (save your work first) or restart later; Koda FX continues where you left off. If CABLE Input and CABLE Output still don't appear after restarting, check that they are enabled in Windows sound settings, or install VB-Cable again from **Settings › About › Run setup again**.

**My microphone isn't detected.**
Make sure it is plugged in and enabled in Windows sound settings, and that Windows lets apps use the microphone (**Settings › Privacy & security › Microphone**, with access for desktop apps). Koda FX notices when a microphone is plugged in and picks it up automatically; you can also choose it on the **Device** screen.

**Is it safe with games that use anti-cheat?**
Yes. Koda FX itself is a normal app and VB-Cable is a digitally signed driver, so Windows does not need to be put into "test mode" and anti-cheat systems don't block it.

**My voice sounds doubled, robotic or pumping in a call.**
The app is probably processing your voice a second time. Turn off its noise suppression, echo cancellation and automatic gain control (see [Use it in apps](#use-it-in-discord-obs-games-and-other-apps)).

**People hear themselves (echo) when I use speakers.**
Open the **Voice** screen and check that **Echo cancellation** is on and shows **Cancelling** while others talk. If it says **No access to PC audio**, Windows did not let Koda FX capture what the PC plays (it needs Windows 10 2004 or later); Koda FX keeps retrying. Raising the strength to **High** or using headphones also helps.

**Something else is wrong.**
Open **Settings › About › Copy diagnostic report** and look at the warnings, or open the logs folder from the same screen.

## Uninstall

Open **Windows Settings › Apps › Installed apps**, find **Koda FX** and choose **Uninstall**. You can also run `Koda FX Setup` again and choose to remove it. Your settings and sounds in `%APPDATA%\KodaFX` are kept unless you choose to delete your data.

VB-Cable is a separate program: if you no longer need it, uninstall it from the same list.

## For developers

Koda FX is built with Rust and Tauri 2, with a SvelteKit interface. To learn how it is put together or to build it yourself:

- [Architecture overview](docs/architecture.md)
- [Implementation notes per phase](docs/implementation/)
- [Installer](docs/installer.md) and [architecture decisions](docs/adr/)
- Project rules for contributors and AI agents: [AGENTS.md](AGENTS.md)

Build requirements: Rust stable (MSVC toolchain) with Visual Studio Build Tools 2022, Node.js 20.19+ or 22.12+.

```powershell
# From the repository root
cargo test --workspace
# From app/
npm install
npm run tauri dev
```

## License

Koda FX is released under the [MIT License](LICENSE). Third-party components and their licenses are listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

VB-Cable is made by VB-Audio Software and is distributed only by them under their own terms; Koda FX does not include it.
