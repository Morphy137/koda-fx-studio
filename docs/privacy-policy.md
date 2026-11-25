---
title: Koda FX privacy policy
permalink: /privacy-policy/
---

# Koda FX — Privacy policy

*Last updated: 2026-11-25. [Versión en español más abajo](#koda-fx--política-de-privacidad).*

Koda FX is a Windows desktop app that processes your microphone in real time. It is developed
by an individual (Morphy137) and published as open source under the MIT licence.

## Summary

**Koda FX does not collect, send or sell any personal data.** Everything it does happens on your
computer. It has no account, no analytics, no telemetry, no advertising and no crash reporting
service, and it does not connect to the internet.

## Microphone

Koda FX asks Windows for access to the microphone because that is its purpose: it captures your
voice, applies the effects you choose (noise suppression, equaliser, dynamics, voice effects,
reverb) and sends the processed audio to the output you choose — your headphones and the
VB-Cable virtual device that other apps (Discord, OBS, games) use as their microphone.

- Audio is processed in memory, in real time, and is **never recorded, stored or transmitted**
  by Koda FX.
- The noise suppression and voice models run **locally** on your computer; no audio is sent to
  any server.
- Where your processed voice goes after it leaves Koda FX (for example a voice call) is decided
  by the app you send it to, under that app's own privacy policy.
- You can withdraw access at any time in Windows Settings › Privacy & security › Microphone.

## Data stored on your computer

Koda FX keeps these files only on your computer, in your user profile:

- **Settings and presets** (devices, effect parameters, shortcuts, per-app profiles).
- **Soundboard library**: references to the sound files you add.
- **Impulse responses**: copies of the reverb files you import.
- **Log files**: technical events and errors, kept for 7 days, used only for troubleshooting.
  They contain device names and app names, never audio. They never leave your computer unless
  you copy them yourself (Settings › About › "Copy diagnostic report" puts the report on your
  clipboard; nothing is sent).
- **Per-app profiles** read the names of running processes to switch presets; this list is used
  in memory and is not stored beyond the rules you create.

Uninstalling the Microsoft Store version removes the files it created. The installer version asks
whether to keep or delete them.

## Network

Koda FX makes no network connections. The only web links in the app (for example VB-Audio's
download page for the VB-Cable driver) open in your web browser when you click them.

## Third-party software

The VB-Cable virtual audio driver is developed and distributed by VB-Audio Software, not by
Koda FX. When you install it from VB-Audio's website, VB-Audio's own terms and privacy policy
apply. The Microsoft Store processes your download and update of Koda FX under Microsoft's
privacy statement.

## Children

Koda FX does not knowingly collect any data from anyone, including children.

## Changes and contact

Changes to this policy are published on this page with a new date. Questions: open an issue in
the project's GitHub repository (https://github.com/Morphy137/koda-fx-studio/issues).

---

# Koda FX — Política de privacidad

*Última actualización: 2026-11-25.*

Koda FX es una aplicación de escritorio para Windows que procesa tu micrófono en tiempo real. La
desarrolla una persona (Morphy137) y se publica como código abierto bajo la licencia MIT.

## Resumen

**Koda FX no recopila, envía ni vende ningún dato personal.** Todo lo que hace ocurre en tu
equipo. No tiene cuentas, analíticas, telemetría, publicidad ni servicio de informes de
errores, y no se conecta a internet.

## Micrófono

Koda FX pide a Windows acceso al micrófono porque esa es su función: captura tu voz, aplica los
efectos que elijas (supresión de ruido, ecualizador, dinámica, efectos de voz, reverberación) y
envía el audio procesado a la salida que elijas: tus auriculares y el dispositivo virtual
VB-Cable que otras aplicaciones (Discord, OBS, juegos) usan como micrófono.

- El audio se procesa en memoria, en tiempo real, y Koda FX **nunca lo graba, guarda ni
  transmite**.
- La supresión de ruido y los modelos de voz se ejecutan **localmente** en tu equipo; no se
  envía audio a ningún servidor.
- Adónde va tu voz procesada después de salir de Koda FX (por ejemplo, una llamada) lo decide la
  aplicación a la que la envías, bajo su propia política de privacidad.
- Puedes retirar el acceso cuando quieras en Configuración de Windows › Privacidad y seguridad ›
  Micrófono.

## Datos guardados en tu equipo

Koda FX guarda estos archivos solo en tu equipo, en tu perfil de usuario:

- **Ajustes y presets** (dispositivos, parámetros de efectos, atajos, perfiles por app).
- **Biblioteca del soundboard**: referencias a los archivos de sonido que añades.
- **Respuestas al impulso**: copias de los archivos de reverberación que importas.
- **Registros**: eventos técnicos y errores, conservados 7 días, usados solo para resolver
  problemas. Contienen nombres de dispositivos y de aplicaciones, nunca audio. No salen de tu
  equipo salvo que los copies tú (Ajustes › Acerca de › «Copiar informe de diagnóstico» lo deja
  en el portapapeles; no se envía nada).
- **Perfiles por app**: leen los nombres de los procesos en ejecución para cambiar de preset;
  esa lista se usa en memoria y no se guarda más allá de las reglas que creas.

Desinstalar la versión de Microsoft Store elimina los archivos que creó. La versión con
instalador pregunta si quieres conservarlos o borrarlos.

## Red

Koda FX no realiza conexiones de red. Los únicos enlaces web de la aplicación (por ejemplo, la
página de descarga del controlador VB-Cable de VB-Audio) se abren en tu navegador al pulsarlos.

## Software de terceros

El controlador de audio virtual VB-Cable lo desarrolla y distribuye VB-Audio Software, no Koda
FX. Al instalarlo desde el sitio de VB-Audio se aplican sus propios términos y política de
privacidad. Microsoft Store gestiona la descarga y las actualizaciones de Koda FX según la
declaración de privacidad de Microsoft.

## Menores

Koda FX no recopila a sabiendas datos de nadie, incluidos menores.

## Cambios y contacto

Los cambios de esta política se publican en esta página con una fecha nueva. Preguntas: abre un
issue en el repositorio de GitHub del proyecto
(https://github.com/Morphy137/koda-fx-studio/issues).
