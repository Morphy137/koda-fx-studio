# Mute sync: manual verification with Discord (Phase 7.3)

Goal: the mute state never desyncs between the microphone, the app and Discord.

Setup: K688 on USB, Koda FX running with `CABLE Output` as Discord's input device, a second
person (or a second account on another device) in a voice channel, a reverb/delay effect on.

1. **Device mute, voice**: speak, then touch-mute the K688. The title bar shows "Device mute" and
   a "Muted" button within ~100 ms. The other side hears silence at once; the reverb tail must
   not be audible after the mute. Unmute: no tail from before the mute, no click.
2. **App mute**: press Ctrl+M. Same silence on Discord; the chip stays hidden; the button is red.
3. **Soundboard, default** (Settings > Behavior, option off): play a sound while muted by either
   mute. The other side keeps hearing the sound.
4. **Soundboard silenced** (option on): repeat. The sound is inaudible to the other side under
   both mutes, with a short fade (no click) and audible again after unmuting. The monitor
   (your headphones) is unaffected.
5. **Both mutes**: app mute plus device mute, then release one at a time: the button/chip must
   always match what the other side hears (silent while at least one is on).
6. **Flicker**: tap the K688 mute rapidly; the chip must not blink on every tap (it hides after
   ~0.4 s of the device being unmuted).
