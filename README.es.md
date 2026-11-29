# Koda FX

[English](README.md) · **Español**

**Haz que tu micrófono suene genial en cualquier aplicación.** Koda FX limpia tu voz, le agrega efectos divertidos y reproduce sonidos desde una botonera, y entrega el resultado a Discord, OBS, Zoom, tus juegos o cualquier otra aplicación como un micrófono virtual.

![Pantalla de inicio de Koda FX](docs/screenshots/v0.3.2/06-home.png)

Koda FX es una aplicación gratuita para Windows pensada para quienes hablan por micrófono: jugadores, streamers, podcasters, personas que pasan el día en llamadas o cualquiera que quiera sonar mejor sin aprender a usar programas de audio. Funciona con **cualquier micrófono**. El Fifine K688 tiene algunos extras (ver [Funciones](#funciones)), pero no es necesario.

> Koda FX es un proyecto independiente. No está afiliado ni respaldado por Fifine, VB-Audio, Discord ni Microsoft. Los nombres de productos son marcas de sus respectivos dueños.

> Capturas de pantalla con la interfaz en inglés; la aplicación también está disponible en español.

## Contenido

- [Funciones](#funciones)
- [Cómo funciona](#cómo-funciona)
- [Requisitos](#requisitos)
- [Instalación y primer uso](#instalación-y-primer-uso)
- [Úsalo en Discord, OBS, juegos y otras aplicaciones](#úsalo-en-discord-obs-juegos-y-otras-aplicaciones)
- [Stream Safe](#stream-safe)
- [Privacidad](#privacidad)
- [Solución de problemas](#solución-de-problemas)
- [Desinstalar](#desinstalar)
- [Para desarrolladores](#para-desarrolladores)
- [Licencia](#licencia)

## Funciones

**Voz limpia.** Con un clic en un preset (Natural, Podcast, Broadcast, Gaming, Warm) tu voz pasa por una cadena de estudio completa: eliminación de ruido (incluido un eliminador de ruido de alta calidad basado en IA que funciona en tu propio equipo), una puerta de ruido que silencia el micrófono entre frases, un ecualizador, un compresor que iguala las partes fuertes y suaves, un de-esser para las «s» ásperas y un limitador que evita la saturación. Puedes abrir cualquier paso y ajustarlo a tu gusto, o simplemente usar los presets.

![Cadena de voz con el ecualizador abierto](docs/screenshots/v0.3.2/08-voice-equalizer.png)

**Efectos de voz.** Conviértete en robot, gigante, ardilla, demonio, locutor de radio y más con voces de personaje listas para usar, o crea la tuya con un catálogo de 25 efectos (auto-tune, armonizador, reverberación, audio 8D, cinta vintage, walkie-talkie, sintetizador de 8 bits, un censor tipo «bip» y otros). Cada efecto tiene una descripción corta y puedes escucharlo antes de agregarlo.

| Voces de personaje | Catálogo de efectos |
| --- | --- |
| ![Voces de personaje y la cadena de efectos](docs/screenshots/v0.3.2/09-effects-characters.png) | ![Catálogo de efectos](docs/screenshots/v0.3.2/10-effects-catalog.png) |

**Botonera de sonidos.** Agrega archivos WAV, MP3, OGG o FLAC y reprodúcelos en tus llamadas y transmisiones con un clic o un atajo de teclado. Eliges qué tan fuerte suenan para tu audiencia y para tus propios audífonos, y Koda FX puede bajar tu voz automáticamente mientras suena un sonido.

![Botonera de sonidos](docs/screenshots/v0.3.2/11-soundboard.png)

**Stream Safe.** Comparte tu pantalla con sonido sin eco ni voz duplicada. Ver [Stream Safe](#stream-safe) más abajo.

**Pensado para el uso diario.**
- **Perfiles por aplicación:** cambia de preset automáticamente cuando se abre un juego o una aplicación, y vuelve al anterior cuando se cierra.
- **Atajos globales:** silencia el micrófono, cambia de preset o de voz y reproduce sonidos sin salir del juego.
- **Escúchate:** monitoreo opcional en tus audífonos, para ajustar tu sonido de oído.
- **Inicia con Windows** (opcional) y se queda en la bandeja del sistema.
- **Temas y colores de acento**, interfaz en inglés y español.

![Ajustes con los temas](docs/screenshots/v0.3.2/14-settings-look.png)

**Extras para el Fifine K688 (opcional).** Si tienes un Fifine K688, Koda FX lo reconoce, usa la configuración adecuada para él y muestra cuándo está activo su botón táctil de silencio. Cualquier otro micrófono tiene las mismas funciones de audio.

## Cómo funciona

Koda FX se ubica entre tu micrófono y tus aplicaciones. Escucha tu micrófono real, procesa tu voz y envía el resultado a un cable de audio virtual gratuito llamado **VB-Cable**. Para tus aplicaciones, VB-Cable es un micrófono más, llamado **CABLE Output**. Lo eliges como micrófono en cada aplicación y estas escuchan tu voz procesada.

```mermaid
flowchart LR
    mic["🎙️ Tu micrófono"] --> koda["Koda FX<br/>voz limpia · efectos · botonera"]
    koda --> cable["VB-Cable<br/>micrófono virtual<br/><b>CABLE Output</b>"]
    cable --> apps["Discord · OBS · juegos<br/>Zoom · cualquier aplicación"]
    koda -. opcional .-> phones["🎧 Tus audífonos<br/>(para escucharte)"]
```

Tu micrófono real sigue disponible para otras aplicaciones y tus audífonos funcionan como siempre.

## Requisitos

- **Windows 10** (versión 2004 o posterior) o **Windows 11**, de 64 bits.
- **Cualquier micrófono**: USB, de diadema, el de una cámara web o una interfaz de audio.
- **VB-Cable**, un cable de audio virtual gratuito de VB-Audio. Es un controlador de audio pequeño y **firmado digitalmente**, por lo que funciona con juegos protegidos por sistemas anti-trampas. Koda FX **no** lo incluye: lo descargas tú desde la [página oficial de VB-Audio](https://vb-audio.com/Cable/), y la guía de primer uso abre esa página, encuentra el archivo en tu carpeta de Descargas, comprueba su firma y lo instala por ti. Windows pide permiso y puede pedir reiniciar.
- WebView2, que ya viene con Windows 11 y con Windows 10 actualizado. El instalador lo agrega si falta.

## Instalación y primer uso

1. **Descarga y ejecuta `Koda FX Setup`.** Se instala solo para tu usuario de Windows, así que no necesita permisos de administrador.

   | Bienvenida | Listo |
   | --- | --- |
   | ![Pantalla de bienvenida de Koda FX Setup](docs/screenshots/v0.3.2/installer-01-welcome.png) | ![Koda FX Setup terminado](docs/screenshots/v0.3.2/installer-05-finish.png) |

   > **Windows SmartScreen:** el instalador todavía no tiene firma de código, así que Windows puede mostrar «Windows protegió su PC». Haz clic en **Más información** y luego en **Ejecutar de todas formas**. Hazlo solo con una copia descargada de este proyecto.

2. **Sigue la guía de primer uso.** La primera vez que se abre, Koda FX revisa lo que necesita y te acompaña paso a paso:
   - **Revisión:** busca VB-Cable, tu micrófono y tus audífonos o parlantes. Si falta VB-Cable, te guía en la descarga y la instalación (y en el reinicio, si Windows lo pide; Koda FX continúa donde lo dejaste).
   - **Configuración rápida:** elige tu micrófono (di algo y mira el medidor), cuéntale cómo es tu habitación, elige un sonido inicial y mira cómo configurar tus aplicaciones.
   - **Recorrido:** una visita guiada corta por las pantallas principales.

   ![Guía de primer uso: elegir el micrófono](docs/screenshots/v0.3.2/01-first-run-microphone.png)

   Puedes omitir la guía o dejarla para más tarde. Vuelve a abrirla cuando quieras desde **Ajustes › Acerca de › Repetir configuración**.

## Úsalo en Discord, OBS, juegos y otras aplicaciones

Los pasos son los mismos en casi todas las aplicaciones:

1. Abre los ajustes de **voz**, **audio** o **micrófono** de la aplicación.
2. Elige como **dispositivo de entrada** (micrófono) **CABLE Output (VB-Audio Virtual Cable)**.
3. Si la aplicación ajusta la sensibilidad de entrada automáticamente, desactívalo y deja la sensibilidad baja: la puerta de ruido de Koda FX ya se encarga.
4. Desactiva la **supresión de ruido**, la **cancelación de eco** y el **control automático de ganancia** de la aplicación, si los tiene. Koda FX ya hace ese trabajo (también la cancelación de eco, mira más abajo), y hacerlo dos veces empeora tu voz.
5. Deja la **salida** de la aplicación (parlantes o audífonos) como está.

Algunas indicaciones:
- **Discord:** Ajustes de usuario › Voz y video › Dispositivo de entrada.
- **OBS Studio:** agrega una fuente *Captura de entrada de audio* con **CABLE Output** como dispositivo (y desactiva la fuente de tu micrófono real, para que tu voz no se grabe dos veces).
- **Eco:** si en una llamada los demás se oyen a sí mismos por tu micrófono, el sonido vuelve desde tus parlantes o audífonos. La **cancelación de eco** de Koda FX (encendida en los presets Natural, Gaming, Locutor y Cálido) escucha lo que suena en tu PC y lo quita de tu voz; nunca quita el monitoreo ni el soundboard de Koda FX. Los **audífonos** evitan el eco por completo, así que con audífonos puedes apagarla. Con parlantes, déjala encendida y prueba la intensidad **Alta** solo si todavía se cuela algo de eco.
- **Juegos:** la mayoría usa el micrófono predeterminado de Windows. Elige **CABLE Output** en los ajustes de audio del juego o, si el juego no tiene esa opción, pon **CABLE Output** como dispositivo de grabación predeterminado en la configuración de sonido de Windows.

## Stream Safe

Cuando compartes pantalla con sonido (por ejemplo, en Discord), la llamada puede captar más de lo que quieres: tu propia voz de vuelta como eco, sonidos duplicados o todo el audio del escritorio.

Koda FX lo evita desde el diseño: envía tu voz al cable virtual de una forma que la pantalla compartida no capta, así que nadie te escucha dos veces.

Además, la pantalla **Stream Safe** revisa tu configuración de audio de Windows y explica con palabras simples cualquier cosa que todavía pueda meter audio no deseado en tu transmisión, y cómo corregirlo. También muestra qué aplicaciones están reproduciendo sonido y por dónde. Nunca cambia la configuración de Windows por su cuenta. Activa el **Modo transmisión** mientras compartes pantalla: Koda FX silencia su propio monitoreo, para que tus audífonos no devuelvan tu voz a la transmisión.

![Stream Safe con el modo transmisión activado](docs/screenshots/v0.3.2/12-stream-safe.png)

## Privacidad

- Todo ocurre **en tu equipo**. Tu voz se procesa localmente, incluido el eliminador de ruido basado en IA.
- Koda FX **no tiene cuentas, telemetría ni publicidad**. No envía tu audio, tus ajustes ni tus registros a ningún lado.
- Los registros se quedan en tu PC (`%LOCALAPPDATA%\KodaFX\logs`) y sirven solo para resolver problemas. En **Ajustes › Acerca de** puedes abrir la carpeta de registros o copiar al portapapeles un informe de diagnóstico, con tu carpeta de usuario de Windows oculta, por si quieres compartirlo tú.
- Tus ajustes, presets, voces y sonidos se guardan en `%APPDATA%\KodaFX`.

## Solución de problemas

**Mis aplicaciones no escuchan nada.**
Comprueba que Koda FX muestre **En ejecución** y **Cable listo** en la pantalla de inicio, que el dispositivo de entrada de la aplicación sea **CABLE Output (VB-Audio Virtual Cable)** y que Koda FX no esté silenciado (la barra superior muestra **Activo**, no **Silenciado**). Revisa también que tu micrófono no esté silenciado en la configuración de sonido de Windows.

**Koda FX dice que hay un reinicio pendiente después de instalar VB-Cable.**
Windows activa el controlador nuevo después de reiniciar. Haz clic en **Reiniciar ahora** (guarda tu trabajo antes) o reinicia más tarde; Koda FX continúa donde lo dejaste. Si CABLE Input y CABLE Output siguen sin aparecer después de reiniciar, revisa que estén habilitados en la configuración de sonido de Windows o vuelve a instalar VB-Cable desde **Ajustes › Acerca de › Repetir configuración**.

**No se detecta mi micrófono.**
Asegúrate de que esté conectado y habilitado en la configuración de sonido de Windows, y de que Windows permita a las aplicaciones usar el micrófono (**Configuración › Privacidad y seguridad › Micrófono**, con acceso para aplicaciones de escritorio). Koda FX detecta cuando conectas un micrófono y lo toma automáticamente; también puedes elegirlo en la pantalla **Dispositivo**.

**¿Es seguro con juegos que usan anti-trampas?**
Sí. Koda FX es una aplicación normal y VB-Cable es un controlador firmado digitalmente, así que no hace falta poner Windows en «modo de prueba» y los sistemas anti-trampas no lo bloquean.

**Mi voz suena duplicada, robótica o con altibajos en una llamada.**
Probablemente la aplicación está procesando tu voz por segunda vez. Desactiva su supresión de ruido, su cancelación de eco y su control automático de ganancia (ver [Úsalo en otras aplicaciones](#úsalo-en-discord-obs-juegos-y-otras-aplicaciones)).

**Los demás se oyen a sí mismos (eco) cuando uso parlantes.**
Abre la pantalla **Voz** y comprueba que la **cancelación de eco** esté encendida y muestre **Cancelando** mientras hablan los demás. Si dice **Sin acceso al audio del PC**, Windows no dejó a Koda FX capturar lo que suena en el PC (necesita Windows 10 2004 o posterior); Koda FX lo sigue intentando. Subir la intensidad a **Alta** o usar audífonos también ayuda.

**Otro problema.**
Abre **Ajustes › Acerca de › Copiar informe de diagnóstico** y revisa los avisos, o abre la carpeta de registros desde la misma pantalla.

## Desinstalar

Abre **Configuración de Windows › Aplicaciones › Aplicaciones instaladas**, busca **Koda FX** y elige **Desinstalar**. También puedes volver a ejecutar `Koda FX Setup` y elegir quitarlo. Tus ajustes y sonidos en `%APPDATA%\KodaFX` se conservan, salvo que elijas borrar tus datos.

VB-Cable es un programa aparte: si ya no lo necesitas, desinstálalo desde la misma lista.

## Para desarrolladores

Koda FX está hecho con Rust y Tauri 2, con una interfaz en SvelteKit. Para saber cómo está construido o compilarlo tú mismo:

- [Visión general de la arquitectura](docs/architecture.md)
- [Notas de implementación por fase](docs/implementation/)
- [Instalador](docs/installer.md) y [decisiones de arquitectura](docs/adr/)
- Reglas del proyecto para colaboradores y agentes de IA: [AGENTS.md](AGENTS.md)

Requisitos para compilar: Rust estable (toolchain MSVC) con Visual Studio Build Tools 2022, Node.js 20.19+ o 22.12+.

```powershell
# Desde la raíz del repositorio
cargo test --workspace
# Desde app/
npm install
npm run tauri dev
```

## Licencia

Koda FX se publica bajo la [licencia MIT](LICENSE). Los componentes de terceros y sus licencias se detallan en [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

VB-Cable es de VB-Audio Software y solo lo distribuyen ellos, bajo sus propios términos; Koda FX no lo incluye.
