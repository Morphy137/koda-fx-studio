# Propuesta: "Koda FX" — software premium para cualquier micrófono (referencia: Fifine K688)

> Nombre provisional. La idea: una app tipo Elgato Wave Link + Voicemod + NVIDIA Broadcast, **gratis, local y sin suscripciones**, pensada para **cualquier micrófono**. El Fifine K688 es el micrófono de referencia del dueño y tiene un perfil de modelo opcional.
>
> **La app reemplaza a Wave Link**: se construye desde cero y no depende de ningún software con la misma función. Wave Link se desinstala. Las únicas dependencias externas son drivers de audio virtual firmados (VB-Audio).

---

## 1. Objetivos

| # | Objetivo | Resultado esperado |
|---|---|---|
| 1 | **Voz pro**: limpiar y mejorar la voz | Puerta de ruido, supresión de ruido con IA, EQ, compresor, de-esser y limitador, en tiempo real |
| 2 | **Cambiador de voz**: bromear con amigos | Robot, ardilla, demonio, radio, eco de caverna… además de presets propios |
| 3 | **Compartir pantalla con audio sin eco** | Tus amigos escuchan el juego o video, **nunca su propia voz ni la tuya duplicada** |
| 4 | **Control del hardware** | Ganancia y mute del micrófono activo desde la app; con el perfil K688, además mute táctil y botones |
| 5 | **Toque premium** | UI moderna, animaciones, medidores en vivo, atajos globales y presets (overlay en juego: después de la 1.0) |
| 6 | **Personalizable** | Cadena de efectos modular (arrastrar y soltar) y temas (plugins VST3/CLAP: después de la 1.0) |

---

## 2. Diagnóstico del hardware (datos reales del K688, el micrófono de referencia)

| Elemento | Detalle | Qué podemos hacer |
|---|---|---|
| Modelo | **Fifine K688**: dinámico, cardioide, USB-C + XLR | — |
| USB | `VID_3142 / PID_0068`, driver genérico de Windows | No hace falta un driver propio para capturar audio |
| Conexión | **USB-C directo al PC** | Es la única conexión en uso |
| Captura | Mono, 24-bit / 48 kHz | Captura WASAPI en **modo compartido** (el micrófono sigue disponible para otras apps) |
| Salida de audífonos (jack 3.5 mm) | Endpoint de reproducción, **deshabilitado y sin uso**: no hay audífonos conectados al micrófono | Nada por ahora. Los audífonos van conectados al PC, así que el monitoreo sale por ahí. |
| HID Consumer Control (`0x000C`) | Reportes de 2 bytes | Se pensó que era el mute táctil o la perilla. **Medido en la Fase 0:** no envía ningún reporte al usarlos (ver `docs/research/phase-0.md`). |
| HID Vendor (`0xFF00`, uso `0x55AA`) | Reportes de 257 bytes y feature report de 9 bytes | **Canal privado** de Fifine. Por su tamaño parece un canal de firmware o configuración de fábrica (hipótesis). Ver la sección 7. |
| Perillas físicas | Ganancia y volumen de audífonos | Probablemente son analógicas o de firmware. Hay que confirmar si el firmware las expone por USB. |

> [!NOTE]
> El motor acepta cualquier dispositivo de captura: la elección automática es el micrófono predeterminado de Windows y el K688 solo activa su perfil (canal 0, mute táctil por silencio digital) cuando se detecta por `VID_3142&PID_0068`. Con el micrófono conectado por **XLR** (a una interfaz de audio), todo el procesamiento de voz seguiría funcionando; solo se perdería el control de hardware por USB.

---

## 3. El problema del eco al compartir pantalla (causa probable)

El diagnóstico se hizo con **Elgato Wave Link** instalado, con sus dispositivos virtuales (`Chat Mix`, `System`, `Stream Mix`, etc.). Wave Link **se desinstala**: esta app lo reemplaza. El mecanismo del eco sigue siendo relevante, porque nuestra app podría provocarlo de la misma manera.

Así funcionaba, por lo que se ve:
1. Discord, al compartir pantalla con audio, captura el audio del sistema y **excluye solo su propio proceso**.
2. Si la salida de Discord pasa por Wave Link (por ejemplo, por `Chat Mix`), quien reproduce las voces ya no es Discord, sino **el proceso de Wave Link**.
3. Discord no lo excluye, así que captura la voz de tus amigos y se la reenvía: **eco**.

```mermaid
flowchart LR
    A["Discord: voz de amigos"] --> B["Elgato Chat Mix"]
    B --> C["Proceso Wave Link"]
    C --> D["Audífonos"]
    C --> E["Mezcla del sistema"]
    E --> F["Captura de pantalla de Discord"]
    F -->|"eco"| G["Amigos se escuchan a sí mismos"]
```

**Prueba inmediata, sin programar:** en Discord → Voz y video → **Dispositivo de salida = tus audífonos físicos** ("Audífonos PRO"), no un dispositivo virtual. Comparte después una **ventana** en vez de la pantalla completa.

### Cómo lo resolverá la app (función "Stream Safe")
- **Base (1.0):** un asistente que detecta configuraciones riesgosas y las corrige, más **enrutamiento por aplicación** (elegir a qué salida va cada app, como el menú de Windows "Volumen de la aplicación y preferencias del dispositivo", pero desde nuestra UI).
- Usaremos la **captura loopback por proceso** de Windows (`AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK`, disponible desde Windows 10 2004). Con ella podemos crear una mezcla que **incluya solo ciertas apps** (juego, navegador) o que **excluya** otras (Discord, la propia app).
- **Mezcla Stream (opcional):** publicar esa mezcla exige un **segundo cable virtual** (VB-Cable A+B, ver ADR 0002). Con un solo VB-Cable no existe el dispositivo "Fifine Stream".
- Un indicador te avisará si la configuración actual puede producir eco.

> [!WARNING]
> **Resuelto en parte (Fase 0, 2026-11-11).** El riesgo era real: Discord capta lo que la app reproduce en modo compartido. La salida a `CABLE Input` se hará en **modo exclusivo**, que Discord no capta (confirmado en una llamada). Queda el monitoreo, que se silenciará con un "modo transmisión". Planteamiento original: nuestra app reproduce audio en dos sitios: en `CABLE Input` (el micrófono virtual) y en tus audífonos (el monitoreo de tu voz). Los audífonos están conectados al PC, así que el monitoreo sale por la **salida principal**. Si Discord, al compartir pantalla completa, captura todo lo que suena en el sistema salvo su propio proceso, capturaría también lo que reproduce nuestra app y **tu voz saldría duplicada** en la transmisión. Hay que medirlo antes de diseñar la Fase 6. Mitigaciones posibles: compartir una ventana en vez de la pantalla, apagar el monitoreo al compartir, o usar la mezcla Stream con el segundo cable.

---

## 4. Funciones propuestas

### 4.1 Cadena de voz ("Voice Chain")
El orden es configurable y cada módulo puede activarse o saltarse (bypass):

| Módulo | Implementación | Notas |
|---|---|---|
| Filtro paso alto | Biquad | Quita el retumbe (60–120 Hz) |
| Puerta de ruido / expansor | Detector RMS con histéresis | Con umbral automático ("aprender silencio") |
| **Supresión de ruido IA** | **RNNoise** (ligero, BSD) o **DeepFilterNet** (mejor calidad, MIT/Apache) | Elimina teclado, ventilador, perro, etc. RNNoise trabaja en tramas fijas de 480 muestras (10 ms de latencia propia). |
| EQ paramétrico (8 bandas) | Biquads, con curva interactiva | Presets: "Radio", "Podcast", "Cálida" |
| Compresor | Feed-forward con knee suave | Ajustes de attack, release, ratio y makeup |
| De-esser | Compresor por bandas en 5–9 kHz | — |
| Saturación / "calidez" | Waveshaper con oversampling | — |
| Limitador final | Look-ahead | Evita la saturación digital (clipping) |
| Ganancia de salida | — | Con medidor LUFS / pico |

### 4.2 Cambiador de voz ("Voice FX")
| Efecto | Técnica |
|---|---|
| Pitch arriba/abajo (ardilla / gigante) | Pitch shift en tiempo real con TD-PSOLA propio en Rust (decidido el 2026-11-14; Signalsmith Stretch se probó y se descartó) |
| Formantes (hombre ↔ mujer, monstruo) | Pitch y formantes por separado (envolvente espectral) |
| Robot / Dalek | Modulación en anillo + bitcrusher |
| Vocoder / Auto-tune | Vocoder de canales y corrección de tono (detección YIN) |
| Radio / teléfono / walkie-talkie | Paso banda + distorsión + ruido de estática |
| Cueva / catedral / baño | Reverb algorítmica (red de retardos realimentados, sin archivos); la reverb por convolución usa solo respuestas al impulso que importa el usuario (la app no incluye ninguna) |
| Eco / delay | Delay con retroalimentación (feedback) |
| Alien, demonio, fantasma | Combinaciones preconfiguradas |
| ~~**Voz IA**~~ (Fase 8 del roadmap) | ~~**RVC** vía ONNX Runtime + **DirectML**~~. **Descartada el 2026-11-19:** sonaba metálica con unos 230 ms de retraso (ver `docs/research/phase-8-rvc.md`). |

- **Presets de voz** con iconos, favoritos, atajos globales (por ejemplo, `Ctrl+Alt+1`) y modo "mantener para hablar con efecto".
- **Escuchar mi voz** (monitoreo) mientras eliges un efecto.

### 4.3 Soundboard
- Sonidos (WAV/MP3/OGG) asignados a teclas, que se mezclan en el micrófono virtual **y** en tus audífonos.
- Volumen individual, recorte y modo repetir o detener.
- Ducking opcional: baja tu voz mientras suena el efecto.

### 4.4 Mezclador y enrutamiento
**En la 1.0:**
- Canales propios: **Micrófono** y **Soundboard**, con dos destinos: el micrófono virtual y el monitoreo en tus audífonos.
- Enrutamiento por aplicación (ver la sección 3).

**Después de la 1.0 (backlog):**
- Mezclador completo estilo Wave Link, con canales por app (Sistema, Juego, Navegador, Música, Chat) y mezclas **Monitor** y **Stream** independientes. Requiere más dispositivos virtuales (un cable por canal o por mezcla), porque capturar el audio de una app y volver a reproducirlo lo duplicaría si la app sigue sonando en su salida original.

### 4.5 Control del hardware del micrófono (K688 como perfil de referencia)
| Función | Vía | Estado |
|---|---|---|
| Volumen digital de captura | UAC Feature Unit / `IAudioEndpointVolume` | ✅ Estándar |
| Mute por software (`IAudioEndpointVolume`) | UAC Feature Unit | ✅ Estándar |
| Detectar el mute táctil | Silencio digital en la captura (único método: ni HID ni el estado UAC cambian) | ✅ Hecho (Fase 7, perfil K688) |
| Encender el LED desde la app | Canal privado | ⚠️ Probablemente inviable: exige escribir a ciegas en el canal privado |
| Leer la perilla de ganancia | HID o canal privado | ❌ No es posible: las perillas no se informan por USB (Fase 0) |
| Jack de audífonos y monitoreo directo por hardware | Endpoint de reproducción y topología UAC | ⏸️ Opcional: hoy no hay audífonos conectados al micrófono |

### 4.6 Experiencia "premium"
- UI oscura y clara, animaciones fluidas y medidores a 60 fps. (Se planteó Mica/Acrylic de Windows 11; se descartó en la Fase 3 porque choca con el estilo plano «Retro-Mod Flat».)
- Visualizador en vivo: forma de onda, espectro y reducción de ganancia del compresor.
- **Asistente de primer uso**: detecta el micrófono (y su perfil, si es un modelo conocido), mide el ruido de tu habitación y propone un preset.
- **Overlay en juego** (después de la 1.0): muestra el efecto activo o el mute.
- Icono en la bandeja del sistema, inicio con Windows y perfiles por app (por ejemplo, "si abro Valorant → preset Gaming").
- Exportar e importar presets (`.fspreset`, JSON).
- Idiomas: **español e inglés** desde el día 1.
- Sin telemetría y 100% local.

---

## 5. Arquitectura

```mermaid
flowchart TD
    MIC["Fifine K688 (USB-C)"] -->|"WASAPI compartido"| CAP["Captura"]
    CAP --> CHAIN["Voice Chain: Gate, IA Denoise, EQ, Comp, Limiter"]
    CHAIN --> FX["Voice FX: Pitch, Formant, Robot, Reverb"]
    SB["Soundboard"] --> MIX
    FX --> MIX["Mezclador"]
    MIX -->|"Mezcla Mic"| VMIC["Micrófono virtual: Fifine Voice (VB-Cable)"]
    MIX -->|"Monitoreo"| PHONES["Audífonos del PC"]
    APPS["Apps: loopback por proceso"] -.->|"opcional"| VSTR["Mezcla Stream (segundo cable)"]
    HID["HID K688"] <--> CORE["Servicio núcleo"]
    CORE <--> CHAIN
    UI["UI Tauri"] <-->|"IPC"| CORE
```

### Componentes
| Capa | Tecnología propuesta | Motivo |
|---|---|---|
| **Motor de audio** | **Rust** (crate `windows` para WASAPI en modo compartido, hilo en tiempo real con MMCSS "Pro Audio") | Latencia baja, seguridad de memoria y sin pausas por recolector de basura |
| DSP | Código propio (remuestreo Hermite y PSOLA propios; no se usan `rubato` ni Signalsmith Stretch), RNNoise (`nnnoiseless`) / DeepFilterNet 3 (`deep-filter-rt`, en CPU) | El tamaño de bloque lo dicta el período de WASAPI (480 muestras con 10 ms). Los módulos con trama fija (RNNoise) usan una cola interna y declaran su latencia. |
| Plugins | Host **VST3 / CLAP** (después de la 1.0) | Usar plugins gratuitos de terceros |
| **UI** | **Tauri 2 + SvelteKit 5 + TypeScript**, Canvas/WebGL para medidores | Aspecto premium con poco consumo, a diferencia de Electron |
| HID | Crate `hidapi` | Lectura de botones y perillas. El canal privado, solo lectura. |
| Persistencia | JSON en `%APPDATA%/KodaFX` | Presets y perfiles |
| Instalador | NSIS (Tauri bundler) | No instala drivers: VB-Cable se instala aparte, guiado por el asistente |

**Objetivo de latencia (medido en la Fase 0):** unos **21 ms** del micrófono a `CABLE Input` con la cadena vacía (10 ms de captura en modo compartido, la cola intermedia y 2 ms de salida en modo exclusivo), más unos **36 ms** dentro de VB-Cable: alrededor de **57 ms** hasta la app que escucha. RNNoise suma 10 ms y el pitch shift suma lo suyo. La meta original de "menos de 20 ms de punta a punta" no es alcanzable: la captura de un micrófono USB Audio Class 1 en modo compartido no baja de 10 ms y VB-Cable agrega su propio retardo.

---

## 6. El dispositivo virtual (la decisión clave)

Para que Discord y OBS vean "Fifine Voice" como micrófono, hace falta un **driver de audio virtual**. Windows no permite crearlo solo con código de usuario.

| Opción | Pros | Contras | Recomendación |
|---|---|---|---|
| **A. Driver propio** (basado en el ejemplo **SysVAD** de Microsoft / Virtual Audio Driver) | Nombre propio, experiencia premium | Requiere firma de Microsoft: certificado **EV** de empresa + firma por atestación. El modo test-signing es incompatible con los anticheat. | **Descartada** |
| **B. Usar un driver existente**: VB-Cable (VB-Audio) | Funciona hoy, firmado | Depende de un tercero; el nombre del endpoint no es nuestro (se puede renombrar). VB-Cable exige licencia para redistribuirlo, por eso la app no lo incluye: el usuario lo instala desde VB-Audio. | **Elegida** |
| **C. APO** (efecto dentro del endpoint real del K688, estilo Equalizer APO) | Sin dispositivo extra, latencia mínima | No sirve para soundboard, mezclas ni Stream Safe; es más difícil de depurar | No planificada |

> [!IMPORTANT]
> **Decisión (ver `docs/adr/0002-virtual-device-vb-cable.md`): opción B con VB-Cable.** La opción A se descartó: el modo test-signing es incompatible con los anticheat a nivel kernel, y la firma oficial exige un certificado EV de empresa.

---

## 7. Ingeniería inversa del K688

**Objetivo:** saber qué expone el micrófono por las vías estándar (UAC y HID Consumer Control) y, solo en lectura, qué hay en el canal privado `0xFF00/0x55AA`.

**Expectativa realista:** lo estándar (volumen, mute, lectura de botones) es sencillo y cubre casi todo lo útil. El canal privado probablemente **no sea aprovechable**: no se conoce software oficial de Fifine para el K688 que sirva de referencia, y sin esa referencia cualquier escritura sería a ciegas. El plan asume que el control de hardware se queda en **solo lectura**, y que encender el LED desde la app puede no ser posible.

**Pasos:**
1. **Inventario de descriptores**: volcar el *HID Report Descriptor* y los descriptores USB Audio Class (versión UAC, `bcdDevice`, terminales, Feature Units, controles de volumen y mute) con `USBTreeView` y `hidapi`.
2. **Observación pasiva**: con **Wireshark + USBPcap**, capturar el tráfico mientras tocas el mute y giras las perillas. Así correlacionamos acciones con reportes.
3. **Software oficial**: confirmar si existe alguna herramienta de Fifine (actualizador de firmware o utilidad de configuración). Si existe, capturar lo que envía. Si no existe, el canal privado queda en solo lectura de forma definitiva.
4. **Lectura segura**: solo `GetFeature` y reportes de entrada. **Nada de escritura** hasta entender el protocolo.
5. **Escritura controlada** (solo si el paso 3 aportó una referencia): probar comandos uno por uno, documentándolos antes en `docs/protocol-k688.md`.

> [!CAUTION]
> Escribir en un canal privado puede activar el modo de actualización de firmware y, en el peor caso, dejar el micrófono inservible ("brickearlo"). **Nunca** enviaremos comandos desconocidos de forma masiva, y todo quedará detrás de un "modo experto".

> [!NOTE]
> Es posible que el K688 **no** permita controlar la ganancia analógica por software. En ese caso, la app usará ganancia digital antes de la cadena y mostrará una guía para ajustar la perilla física (medidor con "zona verde").

---

## 8. Roadmap por fases

El plan detallado y vigente está en **`docs/roadmap.md`** (Fases 0–9 hasta la 1.0; la voz IA se descartó en la Fase 8). La arquitectura actual está en `docs/architecture.md` y la historia técnica por fase en `docs/implementation/README.md`.

---

## 9. Estructura del repositorio (propuesta)

```
fifine-studio/
├─ crates/
│  ├─ audio-engine/     # WASAPI, hilo RT, grafo de audio
│  ├─ dsp/              # Módulos de efectos (con tests unitarios)
│  ├─ voice-fx/         # Pitch, formantes, vocoder
│  ├─ routing/          # Loopback por proceso, enrutamiento por app
│  ├─ mic-device/       # Hardware del micrófono activo; módulo k688 (HID)
│  └─ core-service/     # Orquestación, presets, IPC
├─ app/                 # Tauri + Svelte (UI)
│  └─ src/lib/i18n/locales/{en,es}.json
├─ tools/               # Scripts de ingeniería inversa / volcados
└─ docs/                # Protocolo K688, arquitectura, ADRs
```

Crates previstos que se crean cuando llegue su fase: `crates/soundboard` (decodificación y reproducción de archivos, Fase 5) y `crates/voice-ai` (inferencia ONNX, Fase 8). Van aparte porque hacen I/O, y `dsp` y `voice-fx` son DSP puro. *(Actualizado: `crates/voice-ai` nunca se fusionó porque la voz IA se descartó; en su lugar existen `crates/denoise-hq` (DeepFilterNet 3) y `crates/system-setup` (primer uso). La estructura real está en `docs/architecture.md`.)* Las herramientas de `tools/` escritas en Rust se agregan como miembros del workspace.

**Calidad:** tests unitarios de cada módulo DSP (respuesta en frecuencia, ausencia de NaN y denormales, coincidencia bit a bit en bypass), benchmarks de latencia y CI en GitHub Actions (`cargo fmt --check`, `cargo clippy -D warnings`, `cargo test` y `npm run check`), que se configura en la Fase 0.

---

## 10. Riesgos

| Riesgo | Impacto | Mitigación |
|---|---|---|
| Firma del driver virtual | Alto | Resuelto: VB-Cable (firmado). Nunca usar test-signing (anticheat). |
| Protocolo HID sin documentar | Bajo | Solo lectura; las funciones de hardware son opcionales y la app funciona completa sin ellas |
| Voz propia duplicada al compartir pantalla | Alto | Validar en la Fase 0 (tarea 0.6) qué captura Discord de lo que reproduce nuestra app; ver la sección 3 |
| Latencia total en modo compartido | Medio | Medir en la Fase 0 y fijar el presupuesto con datos reales |
| Latencia del pitch shift / IA | Medio | Medir Signalsmith Stretch con bloques cortos frente a un PSOLA propio; voz IA como función aparte |
| Rendimiento de RVC con DirectML | Alto | Prototipo de medición adelantado a la Fase 0 (tarea 0.8) |
| Anti-cheat de juegos | Bajo | Ningún driver propio ni inyección en procesos; solo VB-Cable (firmado) y APIs de usuario |
| Licencias (Rubber Band es GPL, VB-Cable) | Medio | Preferir bibliotecas MIT/BSD (Signalsmith, RNNoise, DeepFilterNet) |

---

## 11. Decisiones tomadas (2026-11-04)

1. **Stack:** Rust + Tauri 2 + SvelteKit. Go se descartó porque limitaría el host VST3, el tiempo real y la IA (`docs/adr/0001-stack-rust-tauri.md`).
2. **Dispositivo virtual:** VB-Cable, sin driver propio ni test-signing (`docs/adr/0002-virtual-device-vb-cable.md`).
3. **Alcance de la 1.0:** incluye la voz IA (RVC + DeepFilterNet con DirectML en la RX 9060 XT). *(Sustituida el 2026-11-19: la voz IA y ONNX Runtime/DirectML se descartaron; DeepFilterNet 3 corre en CPU.)*
4. **Uso:** ~~solo personal, sin distribución~~. *(Cambiado el 2026-11-25: código abierto bajo MIT, repo público y distribución prevista en Microsoft Store.)*
5. **Stream Safe:** ni la voz de los amigos ni **la propia** deben oírse en la transmisión.
6. **Git:** repo en GitHub (público desde 2026-11-25), ramas `main` y `development`.
7. **Ubicación:** carpeta local del propietario (sin ruta absoluta en el repo público).

### Decisiones del 2026-11-10 (revisión de la documentación)

8. **Sin Wave Link:** la app lo reemplaza y se desinstala. No se depende de ningún software con la misma función; solo de drivers de audio virtual de VB-Audio.
9. **WASAPI en modo compartido:** el micrófono debe seguir disponible para otras apps. *(Matizado el 2026-11-11, ver decisión 14.)*
10. **Conexión:** el K688 va por USB-C al PC. No hay audífonos en el jack del micrófono, así que el monitoreo sale por los audífonos del PC.
11. **Hardware en solo lectura:** el canal privado no se escribe salvo que aparezca una referencia oficial.
12. **Alcance de la 1.0:** el mezclador por app, el host VST3/CLAP y el overlay pasan al backlog.
13. **CI:** GitHub Actions desde la Fase 0.

### Decisiones del 2026-11-11 (resultados de la Fase 0)

14. **Modos de WASAPI:** captura y monitoreo en modo compartido; salida a `CABLE Input` en **modo exclusivo**. Medido: en modo compartido, Discord capta esa salida al compartir pantalla completa y duplica la voz; en modo exclusivo no la capta, y el retardo del cable baja de unos 60–90 ms a unos 36 ms.
15. **Pantalla completa:** el dueño comparte siempre el escritorio completo. Stream Safe no puede depender de compartir una ventana.
16. **Monitoreo al transmitir:** el monitoreo en los audífonos sí lo capta Discord. Se resuelve con un "modo transmisión" que lo silencia (Fase 6).
17. **Presupuesto de latencia:** unos 21 ms del micrófono a `CABLE Input` y unos 36 ms dentro de VB-Cable; alrededor de 57 ms hasta Discord con la cadena vacía.
18. **Mute táctil:** se detecta por silencio digital en la captura; la app lo refleja, no lo controla.
