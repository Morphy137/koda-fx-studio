# Propuesta: "Fifine Studio" — software premium para el Fifine K688

> Nombre provisional. La idea: una app tipo Elgato Wave Link + Voicemod + NVIDIA Broadcast, **gratis, local y sin suscripciones**, hecha a medida del K688.

---

## 1. Objetivos

| # | Objetivo | Resultado esperado |
|---|---|---|
| 1 | **Voz pro**: limpiar y mejorar la voz | Puerta de ruido, supresión de ruido con IA, EQ, compresor, de-esser y limitador, en tiempo real |
| 2 | **Cambiador de voz**: bromear con amigos | Robot, ardilla, demonio, radio, eco de caverna… además de presets propios |
| 3 | **Compartir pantalla con audio sin eco** | Tus amigos escuchan el juego o video, **nunca su propia voz ni la tuya duplicada** |
| 4 | **Control del hardware** | Ganancia, mute, monitoreo y botones del K688 desde la app |
| 5 | **Toque premium** | UI moderna, animaciones, medidores en vivo, atajos globales, presets y overlay |
| 6 | **Personalizable** | Cadena de efectos modular (arrastrar y soltar), soporte para plugins VST3/CLAP y temas |

---

## 2. Diagnóstico del hardware (datos reales de tu equipo)

| Elemento | Detalle | Qué podemos hacer |
|---|---|---|
| Modelo | **Fifine K688**: dinámico, cardioide, USB-C + XLR | — |
| USB | `VID_3142 / PID_0068`, driver genérico de Windows | No hace falta un driver propio para capturar audio |
| Captura | Mono, 24-bit / 48 kHz | Captura WASAPI de baja latencia |
| Salida de audífonos (jack 3.5 mm) | Endpoint de reproducción, hoy **deshabilitado** | Monitoreo de la voz procesada |
| HID Consumer Control (`0x000C`) | Reportes de 2 bytes | Probablemente el mute táctil o la perilla. Hay que leerlo para sincronizar el estado. |
| HID Vendor (`0xFF00`, uso `0x55AA`) | Reportes de 257 bytes y feature report de 9 bytes | **Canal privado** de Fifine. Ver la sección 7 (ingeniería inversa). |
| Perillas físicas | Ganancia y volumen de audífonos | Probablemente son analógicas o de firmware. Hay que confirmar si el firmware las expone por USB. |

> [!NOTE]
> Con el micrófono conectado por **XLR** (a una interfaz de audio), todo el procesamiento de voz sigue funcionando. Solo se pierde el control de hardware por USB.

---

## 3. El problema del eco al compartir pantalla (causa probable)

Tienes **Elgato Wave Link** instalado, con dispositivos virtuales (`Chat Mix`, `System`, `Stream Mix`, etc.).

Así funciona hoy, por lo que se ve:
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

**Prueba inmediata, sin programar:** en Discord → Voz y video → **Dispositivo de salida = tus audífonos físicos** ("Audífonos PRO"), no un dispositivo Elgato. Comparte después una **ventana** en vez de la pantalla completa.

### Cómo lo resolverá la app (función "Stream Safe")
- Usaremos la **captura loopback por proceso** de Windows (`AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK`, disponible desde Windows 10 2004). Con ella podemos crear una mezcla que **incluya solo ciertas apps** (juego, navegador) o que **excluya** otras (Discord, la propia app).
- Esa mezcla se publica en un dispositivo virtual **"Fifine Stream"**, y desde ahí puedes compartirla o usarla en OBS.
- Habrá **enrutamiento por aplicación**: elegir a qué salida va cada app, como el menú de Windows "Volumen de la aplicación y preferencias del dispositivo", pero desde nuestra UI.
- Un indicador te avisará si la mezcla de stream contiene audio de apps de chat.

---

## 4. Funciones propuestas

### 4.1 Cadena de voz ("Voice Chain")
El orden es configurable y cada módulo puede activarse o saltarse (bypass):

| Módulo | Implementación | Notas |
|---|---|---|
| Filtro paso alto | Biquad | Quita el retumbe (60–120 Hz) |
| Puerta de ruido / expansor | Detector RMS con histéresis | Con umbral automático ("aprender silencio") |
| **Supresión de ruido IA** | **RNNoise** (ligero, BSD) o **DeepFilterNet** (mejor calidad, MIT/Apache) | Elimina teclado, ventilador, perro, etc. |
| EQ paramétrico (8 bandas) | Biquads, con curva interactiva | Presets: "Radio", "Podcast", "Cálida" |
| Compresor | Feed-forward con knee suave | Ajustes de attack, release, ratio y makeup |
| De-esser | Compresor por bandas en 5–9 kHz | — |
| Saturación / "calidez" | Waveshaper con oversampling | — |
| Limitador final | Look-ahead | Evita la saturación digital (clipping) |
| Ganancia de salida | — | Con medidor LUFS / pico |

### 4.2 Cambiador de voz ("Voice FX")
| Efecto | Técnica |
|---|---|
| Pitch arriba/abajo (ardilla / gigante) | Pitch shift en tiempo real con **Signalsmith Stretch** (MIT) |
| Formantes (hombre ↔ mujer, monstruo) | Pitch y formantes por separado (envolvente espectral) |
| Robot / Dalek | Modulación en anillo + bitcrusher |
| Vocoder / Auto-tune | Vocoder de canales y corrección de tono (detección YIN) |
| Radio / teléfono / walkie-talkie | Paso banda + distorsión + ruido de estática |
| Cueva / catedral / baño | Reverb por convolución (respuestas impulsivas incluidas) |
| Eco / delay | Delay con retroalimentación (feedback) |
| Alien, demonio, fantasma | Combinaciones preconfiguradas |
| **Fase 2 — Voz IA** (opcional) | **RVC** vía ONNX Runtime + **DirectML** (funciona en GPU AMD). Latencia de 150–300 ms. |

- **Presets de voz** con iconos, favoritos, atajos globales (por ejemplo, `Ctrl+Alt+1`) y modo "mantener para hablar con efecto".
- **Escuchar mi voz** (monitoreo) mientras eliges un efecto.

### 4.3 Soundboard
- Sonidos (WAV/MP3/OGG) asignados a teclas, que se mezclan en el micrófono virtual **y** en tus audífonos.
- Volumen individual, recorte y modo repetir o detener.
- Ducking opcional: baja tu voz mientras suena el efecto.

### 4.4 Mezclador y enrutamiento
- Canales: Micrófono, Sistema, Juego, Navegador, Música, Chat y Soundboard.
- Dos mezclas independientes: **Monitor** (lo que tú oyes) y **Stream** (lo que se comparte o graba).
- Enrutamiento por aplicación (ver la sección 3).

### 4.5 Control del hardware K688
| Función | Vía | Estado |
|---|---|---|
| Volumen digital de captura | UAC Feature Unit / `IAudioEndpointVolume` | ✅ Estándar |
| Mute por software, sincronizado con el LED | HID Consumer Control + canal privado | 🔍 Requiere ingeniería inversa |
| Activar y configurar el jack de audífonos | Endpoint de reproducción | ✅ Estándar |
| Leer la perilla de ganancia | Canal privado | 🔍 Por investigar |
| Mezcla de monitoreo directo por hardware | Canal privado | 🔍 Por investigar |

### 4.6 Experiencia "premium"
- UI oscura y clara con efectos de transparencia (Mica/Acrylic de Windows 11), animaciones fluidas y medidores a 60 fps.
- Visualizador en vivo: forma de onda, espectro y reducción de ganancia del compresor.
- **Asistente de primer uso**: detecta el K688, mide el ruido de tu habitación y propone un preset.
- **Overlay en juego** (opcional): muestra el efecto activo o el mute.
- Icono en la bandeja del sistema, inicio con Windows y perfiles por app (por ejemplo, "si abro Valorant → preset Gaming").
- Exportar e importar presets (`.fspreset`, JSON).
- Idiomas: **español e inglés** desde el día 1.
- Sin telemetría y 100% local.

---

## 5. Arquitectura

```mermaid
flowchart TD
    MIC["Fifine K688 (USB)"] -->|"WASAPI exclusivo/compartido"| CAP["Captura"]
    CAP --> CHAIN["Voice Chain: Gate, IA Denoise, EQ, Comp, Limiter"]
    CHAIN --> FX["Voice FX: Pitch, Formant, Robot, Reverb"]
    SB["Soundboard"] --> MIX
    FX --> MIX["Mezclador"]
    APPS["Apps: loopback por proceso"] --> MIX
    MIX -->|"Mezcla Mic"| VMIC["Micrófono virtual: Fifine Voice"]
    MIX -->|"Mezcla Stream"| VSTR["Salida virtual: Fifine Stream"]
    MIX -->|"Mezcla Monitor"| PHONES["Audífonos"]
    HID["HID K688"] <--> CORE["Servicio núcleo"]
    CORE <--> CHAIN
    UI["UI Tauri"] <-->|"IPC"| CORE
```

### Componentes
| Capa | Tecnología propuesta | Motivo |
|---|---|---|
| **Motor de audio** | **Rust** (crate `windows` para WASAPI, hilo en tiempo real con MMCSS "Pro Audio") | Latencia baja, seguridad de memoria y sin pausas por recolector de basura |
| DSP | Código propio + `biquad`, `rubato` (resampling), Signalsmith Stretch (vía FFI), RNNoise / DeepFilterNet | Bloques de 128–256 muestras |
| Plugins | Host **VST3 / CLAP** (fase 3) | Usar plugins gratuitos de terceros |
| **UI** | **Tauri 2 + Svelte/React + TypeScript**, Canvas/WebGL para medidores | Aspecto premium con poco consumo, a diferencia de Electron |
| HID | Crate `hidapi` | Acceso al canal privado y al de botones |
| Persistencia | JSON / TOML en `%APPDATA%` | Presets y perfiles |
| Instalador | MSIX o WiX (Tauri bundler) | Instala el driver virtual |

**Objetivo de latencia:** menos de 20 ms de punta a punta con la cadena básica (Windows en modo compartido con buffer de 10 ms), y menos de 40 ms con pitch shift.

---

## 6. El dispositivo virtual (la decisión clave)

Para que Discord y OBS vean "Fifine Voice" como micrófono, hace falta un **driver de audio virtual**. Windows no permite crearlo solo con código de usuario.

| Opción | Pros | Contras | Recomendación |
|---|---|---|---|
| **A. Driver propio** (basado en el ejemplo **SysVAD** de Microsoft / Virtual Audio Driver) | Nombre propio, experiencia premium | Requiere firma de Microsoft: certificado **EV** (~300 USD/año) + firma por atestación. Para desarrollo sirve el modo test-signing. | **Meta final** |
| **B. Usar un driver existente**: VB-Cable, o el *Elgato Virtual Audio* que ya tienes | Funciona hoy | Depende de terceros; los nombres no son nuestros. VB-Cable exige licencia para distribuirlo. | **Fases 1–2 (MVP)** |
| **C. APO** (efecto dentro del endpoint real del K688, estilo Equalizer APO) | Sin dispositivo extra, latencia mínima | No sirve para soundboard, mezclas ni Stream Safe; es más difícil de depurar | Como modo alternativo "ligero" |

> [!IMPORTANT]
> **Decisión (ver `docs/adr/0002-virtual-device-vb-cable.md`): opción B con VB-Cable.** La opción A se descartó: el modo test-signing es incompatible con los anticheat a nivel kernel, y la firma oficial exige un certificado EV de empresa.

---

## 7. Ingeniería inversa del K688

**Objetivo:** descubrir qué controla el canal privado `0xFF00/0x55AA` (mute, LED, monitoreo, ganancia, EQ interno o firmware).

**Pasos:**
1. **Inventario de descriptores**: volcar el *HID Report Descriptor* y los descriptores USB Audio Class (Feature Units, controles de volumen y mute) con `USBView` y `hidapi`.
2. **Observación pasiva**: con **Wireshark + USBPcap**, capturar el tráfico mientras tocas el mute, giras las perillas y conectas los audífonos. Así correlacionamos acciones con reportes.
3. **Software oficial**: buscar cualquier herramienta de Fifine (actualizador de firmware o utilidad de configuración) y capturar lo que envía.
4. **Lectura segura**: solo `GetFeature` y reportes de entrada. **Nada de escritura** hasta entender el protocolo.
5. **Escritura controlada**: probar comandos uno por uno, documentándolos en `docs/protocol-k688.md`.

> [!CAUTION]
> Escribir en un canal privado puede activar el modo de actualización de firmware y, en el peor caso, dejar el micrófono inservible ("brickearlo"). **Nunca** enviaremos comandos desconocidos de forma masiva, y todo quedará detrás de un "modo experto".

> [!NOTE]
> Es posible que el K688 **no** permita controlar la ganancia analógica por software. En ese caso, la app usará ganancia digital antes de la cadena y mostrará una guía para ajustar la perilla física (medidor con "zona verde").

---

## 8. Roadmap por fases

El plan detallado y vigente está en **`docs/roadmap.md`** (Fases 0–9 hasta la 1.0, con la voz IA incluida).

---

## 9. Estructura del repositorio (propuesta)

```
fifine-studio/
├─ crates/
│  ├─ audio-engine/     # WASAPI, hilo RT, grafo de audio
│  ├─ dsp/              # Módulos de efectos (con tests unitarios)
│  ├─ voice-fx/         # Pitch, formantes, vocoder
│  ├─ routing/          # Loopback por proceso, enrutamiento por app
│  ├─ device-k688/      # HID + UAC del micrófono
│  └─ core-service/     # Orquestación, presets, IPC
├─ app/                 # Tauri + Svelte (UI)
│  └─ src/lib/i18n/locales/{en,es}.json
├─ tools/               # Scripts de ingeniería inversa / volcados
└─ docs/                # Protocolo K688, arquitectura, ADRs
```

**Calidad:** tests unitarios de cada módulo DSP (respuesta en frecuencia, ausencia de NaN y denormales, coincidencia bit a bit en bypass), benchmarks de latencia y CI con `cargo clippy`, `cargo test` y lint del frontend.

---

## 10. Riesgos

| Riesgo | Impacto | Mitigación |
|---|---|---|
| Firma del driver virtual | Alto | Resuelto: VB-Cable (firmado). Nunca usar test-signing (anticheat). |
| Protocolo HID sin documentar | Medio | Lectura antes de escritura; funciones de hardware opcionales |
| Latencia del pitch shift / IA | Medio | Algoritmos de baja latencia; voz IA como función aparte |
| Anti-cheat de juegos y drivers | Bajo | Driver de audio estándar (PortCls/WaveRT), sin hooks |
| Licencias (Rubber Band es GPL, VB-Cable) | Medio | Preferir bibliotecas MIT/BSD (Signalsmith, RNNoise, DeepFilterNet) |

---

## 11. Decisiones tomadas (2026-11-04)

1. **Stack:** Rust + Tauri 2 + SvelteKit. Go se descartó porque limitaría el host VST3, el tiempo real y la IA (`docs/adr/0001-stack-rust-tauri.md`).
2. **Dispositivo virtual:** VB-Cable, sin driver propio ni test-signing (`docs/adr/0002-virtual-device-vb-cable.md`).
3. **Alcance de la 1.0:** incluye la voz IA (RVC + DeepFilterNet con DirectML en la RX 9060 XT).
4. **Uso:** solo personal, sin distribución.
5. **Stream Safe:** ni la voz de los amigos ni **la propia** deben oírse en la transmisión.
6. **Git:** repo privado en GitHub, ramas `main` y `development`.
7. **Ubicación:** `C:\Users\Morphy\Desktop\Morphy\Personal-Projects\Fifine-K688-Software`.
