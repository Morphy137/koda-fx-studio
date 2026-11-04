# Roadmap a la 1.0 — Fifine Studio

> **Cómo usar este documento:** cada fase es independiente y se puede completar en una o varias sesiones. Al terminar una sesión, marca las casillas `[x]` y agrega una entrada en el **registro de sesiones** al final. Para retomar, abre una sesión nueva y di: *"Continuemos con Fifine Studio, fase X"* (el agente debe leer `AGENTS.md` y este archivo).

## Resumen

```mermaid
flowchart LR
    F0["F0 Investigación"] --> F1["F1 Motor de audio"]
    F1 --> F2["F2 Cadena de voz"]
    F1 --> F3["F3 UI base premium"]
    F2 --> F4["F4 Voice FX"]
    F3 --> F4
    F4 --> F5["F5 Soundboard + monitoreo"]
    F1 --> F6["F6 Stream Safe"]
    F0 --> F7["F7 Hardware K688"]
    F2 --> F8["F8 IA: denoise + voz"]
    F5 --> F9["F9 Pulido y 1.0"]
    F6 --> F9
    F7 --> F9
    F8 --> F9
```

| Fase | Nombre | Rama | Sesiones est. | Resultado visible |
|---|---|---|---|---|
| 0 | Investigación y prototipos | `chore/phase-0-research` | 1–2 | Protocolo documentado y viabilidad confirmada |
| 1 | Motor de audio | `feature/audio-engine` | 2–3 | Tu voz pasa por la app y llega a Discord |
| 2 | Cadena de voz | `feature/voice-chain` | 2–3 | Voz limpia: puerta de ruido, EQ, compresor, denoise |
| 3 | UI base premium | `feature/ui-foundation` | 2–3 | App bonita con medidores y controles reales |
| 4 | Voice FX | `feature/voice-fx` | 3–4 | Cambiador de voz con presets y atajos |
| 5 | Soundboard + monitoreo | `feature/soundboard` | 1–2 | Sonidos por tecla, escucharte con efectos |
| 6 | Stream Safe | `feature/stream-safe` | 2 | Compartir pantalla con audio sin eco |
| 7 | Hardware K688 | `feature/k688-hardware` | 1–3 | Mute y LED sincronizados, ganancia |
| 8 | IA | `feature/ai-voice` | 3–4 | DeepFilterNet + voz IA (RVC) en la GPU AMD |
| 9 | Pulido y 1.0 | `chore/release-1.0` | 2 | Instalable, perfiles, asistente, inicio con Windows |

**Total estimado:** 19–28 sesiones. El orden F2 ↔ F3 y F6 ↔ F7 puede intercambiarse.

### Definición de "terminado" (aplica a todas las fases)
- `cargo test --workspace` y `cargo clippy --workspace --all-targets` sin errores; `npm run check` sin errores.
- Textos nuevos en `en.json` y `es.json`.
- Rama fusionada a `development` y casillas actualizadas aquí.
- Probado a mano con el K688 real (cuando aplique).

---

## Fase 0 — Investigación y prototipos
**Objetivo:** eliminar las incógnitas técnicas antes de construir.

### Tareas
- [ ] **0.1 Descriptores USB:** volcar los descriptores UAC (Feature Units, rangos de volumen y mute) y el HID report descriptor de `MI_03` y `MI_04` → `docs/protocol-k688.md`.
- [ ] **0.2 HID pasivo:** herramienta `tools/hid-monitor` (Rust + `hidapi`, **solo lectura**) que imprime los reportes de entrada. Mapear mute táctil, perilla de ganancia, perilla de audífonos y conexión/desconexión del jack.
- [ ] **0.3 Captura USB:** con Wireshark + USBPcap, capturar el tráfico al usar el mute y las perillas. Buscar si Fifine tiene alguna utilidad oficial (firmware) y capturar lo que envía.
- [ ] **0.4 Prototipo WASAPI:** `tools/latency-probe` que captura del K688 y reproduce en VB-Cable. Medir la latencia con buffers de 3, 5 y 10 ms (modo compartido vs. `IAudioClient3` de bajo período).
- [ ] **0.5 Prototipo de loopback por proceso:** capturar el audio de **un** proceso (por ejemplo, el navegador) y luego excluir uno (Discord).
- [ ] **0.6 Prueba de Discord (Stream Safe):** documentar qué captura Discord al compartir *pantalla completa* frente a *una ventana*, y si capta el audio de otro dispositivo de salida que no sea el predeterminado. Probar con y sin Wave Link.
- [ ] **0.7 Instalar VB-Cable** y verificar que Discord lo ve como micrófono.

### Entregables
`docs/protocol-k688.md` completo para lectura, `docs/research/phase-0.md` con mediciones y conclusiones, y las herramientas en `tools/`.

### Criterio de aceptación
Latencia de captura a VB-Cable ≤ 20 ms confirmada; mapa de reportes HID de los controles físicos; estrategia de Stream Safe validada con Discord.

---

## Fase 1 — Motor de audio (`crates/audio-engine`)
**Objetivo:** tubería de audio en tiempo real, robusta y sin cortes.

### Tareas
- [ ] **1.1 Enumeración de dispositivos:** `IMMDeviceEnumerator`; listar entradas y salidas, detectar el K688 por `VID_3142&PID_0068` y VB-Cable por nombre o ID.
- [ ] **1.2 Hot-plug:** `IMMNotificationClient`; reconectar automáticamente si se desconecta el K688 o cambia el dispositivo predeterminado.
- [ ] **1.3 Captura y render con WASAPI** en modo evento, a 48 kHz en `f32` interno; conversión 24-bit → f32 y mono → estéreo.
- [ ] **1.4 Hilo en tiempo real:** MMCSS "Pro Audio", flush de denormales (FTZ/DAZ), sin asignaciones de memoria.
- [ ] **1.5 Buffers lock-free:** ring buffer SPSC (`rtrb`) entre captura y render; compensación de deriva de reloj entre dispositivos (resampling adaptativo con `rubato`).
- [ ] **1.6 Grafo de procesamiento:** trait `Processor { fn process(&mut self, block: &mut AudioBlock) }`, cadena ordenable, cambios de parámetros por mensajes lock-free (UI → audio) y medidores (audio → UI).
- [ ] **1.7 `core-service`:** API `start/stop`, selección de dispositivos y suscripción a medidores. Comandos de Tauri y eventos a ~30 Hz.
- [ ] **1.8 Tests:** pruebas de la cadena con señales sintéticas (sin hardware) y un test manual documentado.

### Criterio de aceptación
Hablando por el K688 con la cadena vacía, Discord recibe la voz por "CABLE Output" sin cortes durante 30 minutos; la reconexión del USB se recupera sola.

---

## Fase 2 — Cadena de voz (`crates/dsp`)
**Objetivo:** voz "de estudio".

### Tareas
- [ ] **2.1 Biquads** (RBJ cookbook): HPF, LPF, peak, shelf; suavizado de coeficientes sin "clics".
- [ ] **2.2 Puerta de ruido / expansor** con histéresis, hold y modo "aprender silencio" (umbral automático).
- [ ] **2.3 Denoise RNNoise** (`nnnoiseless`, Rust puro) con mezcla dry/wet.
- [ ] **2.4 EQ paramétrico de 8 bandas.**
- [ ] **2.5 Compresor** feed-forward (knee suave, attack, release, ratio, makeup) y reporte de reducción de ganancia.
- [ ] **2.6 De-esser** (compresor en 5–9 kHz con sidechain filtrado).
- [ ] **2.7 Saturación** con oversampling 2×.
- [ ] **2.8 Limitador look-ahead** (techo de −1 dBFS).
- [ ] **2.9 Medidores:** pico, RMS y LUFS de corto plazo.
- [ ] **2.10 Presets de fábrica:** "Natural", "Podcast", "Radio", "Gaming", "Cálida".
- [ ] **2.11 Tests:** respuesta en frecuencia, estabilidad (sin NaN ni infinitos), bypass bit a bit y benchmark de CPU (`criterion`).

### Criterio de aceptación
Cadena completa < 3 % de CPU a 48 kHz; un A/B a ciegas suena claramente mejor que la señal cruda.

---

## Fase 3 — UI base premium (`app/`)
**Objetivo:** la app se ve y se siente de marca.

### Tareas
- [ ] **3.1 Sistema de diseño:** tokens (colores, tipografía, espacios), tema oscuro y claro, efecto Mica de Windows 11 (`window-vibrancy`), ventana sin bordes con barra de título propia.
- [ ] **3.2 Componentes:** perilla, fader, toggle, medidor vertical (Canvas a 60 fps), tarjeta de módulo y tooltip.
- [ ] **3.3 Navegación:** Inicio · Voz · Efectos · Soundboard · Mezclador · Dispositivo · Ajustes.
- [ ] **3.4 Pantalla Voz:** cadena drag & drop, bypass por módulo y curva de EQ interactiva.
- [ ] **3.5 Visualizadores:** forma de onda, espectro (FFT en Rust, enviado decimado) y reducción de ganancia.
- [ ] **3.6 Persistencia:** ajustes y presets en `%APPDATA%/FifineStudio` (JSON con versión de esquema y migraciones); exportar e importar `.fspreset`.
- [ ] **3.7 Bandeja del sistema:** mute rápido, cambio de preset y salir.
- [ ] **3.8 i18n completo** (en/es) con selector de idioma.

### Criterio de aceptación
Toda la Fase 2 se controla desde la UI; uso de CPU de la UI en reposo < 2 %.

---

## Fase 4 — Voice FX (`crates/voice-fx`)
**Objetivo:** reemplazar Voicemod para bromear.

### Tareas
- [ ] **4.1 Pitch shift** en tiempo real (Signalsmith Stretch, MIT, vía binding C++ con `cc`, o PSOLA propio), de −12 a +12 semitonos.
- [ ] **4.2 Formantes** independientes del pitch (envolvente espectral por LPC o cepstrum).
- [ ] **4.3 Robot / Dalek** (modulación en anillo + bitcrusher).
- [ ] **4.4 Radio / teléfono / walkie** (paso banda + distorsión + estática + "beep" de PTT).
- [ ] **4.5 Reverb por convolución** (particionada, FFT con `realfft`) con IRs incluidas: cueva, catedral, baño, sala.
- [ ] **4.6 Delay / eco** con feedback y ping-pong.
- [ ] **4.7 Vocoder** (16–32 bandas con portadora interna) y **auto-tune** (detección YIN + corrección a escala).
- [ ] **4.8 Presets de personajes:** ardilla, gigante, demonio, alien, fantasma, robot, niño, anciano, radio, megáfono… con iconos.
- [ ] **4.9 Atajos globales** (`tauri-plugin-global-shortcut`): cambiar preset, "mantener para efecto" y bypass total.
- [ ] **4.10 Pantalla Efectos:** cuadrícula de voces con vista previa en vivo, favoritos y editor de preset (combinar módulos).

### Criterio de aceptación
Cambio de preset sin cortes (crossfade); latencia agregada ≤ 25 ms con pitch shift.

---

## Fase 5 — Soundboard y monitoreo
### Tareas
- [ ] **5.1 Decodificación** WAV/MP3/OGG/FLAC (`symphonia`), precargados y resampleados a 48 kHz.
- [ ] **5.2 Reproductor polifónico** mezclado en el micrófono virtual **y** en tu monitor; volumen por sonido; modos uno, repetir y detener.
- [ ] **5.3 Ducking** de la voz mientras suena un sonido (opcional).
- [ ] **5.4 Atajos por sonido** y pantalla Soundboard (cuadrícula, arrastrar archivos, recortar inicio y fin).
- [ ] **5.5 Monitoreo:** escuchar tu voz procesada por un dispositivo elegido. Por defecto, el jack del K688, que **no** es la salida principal, para que no lo capture Discord (ver Fase 6). Control de volumen y aviso de realimentación.

### Criterio de aceptación
Los sonidos se oyen en Discord y en tus audífonos; tu monitoreo no aparece al compartir pantalla.

---

## Fase 6 — Stream Safe (`crates/routing`)
**Objetivo:** compartir pantalla con audio sin que nadie se escuche a sí mismo, ni tú.

### Tareas
- [ ] **6.1 Loopback por proceso** (`ActivateAudioInterfaceAsync` + `AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK`), en modo incluir y en modo excluir árbol de procesos.
- [ ] **6.2 Lista de apps con audio** (`IAudioSessionManager2`) con icono, nombre y nivel en vivo.
- [ ] **6.3 Enrutamiento por app:** asignar el dispositivo de salida de cada app (API de política de audio usada por Windows/EarTrumpet). Aislar el código no documentado detrás de un trait, con alternativa manual si falla.
- [ ] **6.4 Asistente Stream Safe:** detectar la configuración riesgosa (Discord en un dispositivo Elgato o Wave Link, monitoreo en la salida principal o "Escuchar este dispositivo" activo) y ofrecer arreglarla con un clic.
- [ ] **6.5 Mezcla Stream opcional** (para OBS): solo las apps elegidas.
- [ ] **6.6 Indicador** en la UI: "Stream Safe ✓ / ⚠" con el motivo.

### Criterio de aceptación
Prueba real con amigos: compartir pantalla con audio de un video o juego, sin eco de sus voces ni de la tuya.

---

## Fase 7 — Hardware K688 (`crates/device-k688`)
> El alcance depende de lo descubierto en la Fase 0.

### Tareas
- [ ] **7.1 Volumen y mute de captura** por UAC (`IAudioEndpointVolume`), sincronizados con la UI.
- [ ] **7.2 Lectura HID** de los controles físicos (mute táctil y perillas, si se reportan) → eventos en `core-service`.
- [ ] **7.3 Mute sincronizado:** el mute táctil también silencia el micrófono virtual, y el mute de la app enciende el LED (solo si el protocolo lo permite).
- [ ] **7.4 Jack de audífonos:** activar el endpoint, controlar el volumen y detectar la conexión.
- [ ] **7.5 Pantalla Dispositivo:** estado, firmware o serial, ganancia con "zona verde" guiada y pruebas de controles.
- [ ] **7.6 Modo experto** (oculto): comandos del canal vendor documentados, con confirmación explícita.

### Criterio de aceptación
El estado de mute nunca se desincroniza entre el micrófono, la app y Discord.

---

## Fase 8 — IA (`crates/voice-fx`, módulo `ai`)
**Objetivo:** denoise de alta calidad y voz IA en tu RX 9060 XT.

### Tareas
- [ ] **8.1 ONNX Runtime** (`ort`) con proveedor **DirectML**, descarga del runtime y detección de GPU con alternativa a CPU.
- [ ] **8.2 DeepFilterNet 3** como denoise "Alta calidad" (alternativa a RNNoise), con medición de latencia y CPU/GPU.
- [ ] **8.3 Voz IA (RVC v2):**
  - [ ] Exportar a ONNX el extractor de contenido (HuBERT/ContentVec), el detector de pitch (RMVPE) y el sintetizador.
  - [ ] Inferencia por bloques en un **hilo de trabajo aparte** (nunca en el hilo de audio), con crossfade entre bloques.
  - [ ] Parámetros: tamaño de bloque (latencia vs. calidad), transposición e índice de timbre.
- [ ] **8.4 Gestor de modelos:** importar `.onnx` o `.pth` (conversión con un script de Python en `tools/`), carpeta `models/` (ignorada por Git), miniatura y nombre.
- [ ] **8.5 UI:** pestaña "Voces IA", indicador de latencia real y aviso de carga de GPU.

### Criterio de aceptación
Voz IA estable con latencia ≤ 300 ms sin cortes durante 15 minutos de uso con un juego abierto.

> [!WARNING]
> Riesgo principal del proyecto: rendimiento de RVC con DirectML en RDNA4. La Fase 8 empieza con un prototipo de medición; si no alcanza, se evalúa un modelo más liviano o modo CPU con mayor latencia.

---

## Fase 9 — Pulido y 1.0
### Tareas
- [ ] **9.1 Asistente de primer uso:** detectar el K688, instalar o verificar VB-Cable, medir el ruido de la habitación, elegir preset y configurar Discord (guía con capturas).
- [ ] **9.2 Perfiles por app:** cambiar de preset al detectar un proceso (por ejemplo, `VALORANT.exe`).
- [ ] **9.3 Inicio con Windows** (minimizado en la bandeja) y retomar el último estado.
- [ ] **9.4 Robustez:** registros rotativos (`tracing`), recuperación de fallos del motor y reporte local de errores.
- [ ] **9.5 Rendimiento:** perfilado y presupuesto final (motor < 5 % de CPU sin IA).
- [ ] **9.6 Instalador** NSIS (Tauri bundler), icono y marca "Fifine Studio".
- [ ] **9.7 Documentación de usuario** en `docs/user-guide.md` (es/en).
- [ ] **9.8 Release:** fusionar `development` → `main`, etiqueta `v1.0.0`.

### Criterio de aceptación
Una semana de uso diario sin fallos.

---

## Después de la 1.0 (backlog)
- Host de plugins VST3/CLAP.
- Grabador local (voz cruda y procesada).
- Overlay en juego (efecto activo y mute).
- Entrenamiento de voces RVC propias.
- Integración con Stream Deck o atajos MIDI.

---

## Registro de sesiones
| Fecha | Fase | Qué se hizo | Siguiente paso |
|---|---|---|---|
| 2026-11-04 | — | Propuesta, decisión de stack (Rust + Tauri), estructura del workspace, repo privado en GitHub | Empezar la Fase 0 (tareas 0.1 y 0.2) |
