# Roadmap a la 1.0 — Koda FX

> **Cómo usar este documento:** cada fase es independiente y se puede completar en una o varias sesiones. Al terminar una sesión, marca las casillas `[x]` y agrega una entrada en el **registro de sesiones** al final. Para retomar, abre una sesión nueva y di: *"Continuemos con Koda FX, fase X"* (el agente debe leer `AGENTS.md` y este archivo).

## Resumen

```mermaid
flowchart LR
    F0["F0 Investigación"] --> F1["F1 Motor de audio"]
    F1 --> F2["F2 Cadena de voz"]
    F1 --> F3["F3 UI base premium"]
    F2 --> F4["F4 Voice FX"]
    F3 --> F4
    F4 --> F5["F5 Soundboard"]
    F0 --> F6["F6 Stream Safe"]
    F1 --> F6
    F0 --> F7["F7 Hardware del micrófono"]
    F3 --> F7
    F2 --> F8["F8 IA: denoise + voz"]
    F5 --> F9["F9 Pulido y 1.0"]
    F6 --> F9
    F7 --> F9
    F8 --> F9
```

| Fase | Nombre | Rama | Sesiones est. | Resultado visible |
|---|---|---|---|---|
| 0 | Investigación y prototipos | `chore/phase-0-research` | 2–3 | Protocolo documentado, viabilidad confirmada y CI funcionando |
| 1 | Motor de audio | `feature/audio-engine` | 2–3 | Tu voz pasa por la app, llega a Discord y te escuchas en tus audífonos |
| 2 | Cadena de voz | `feature/voice-chain` | 2–3 | Voz limpia: puerta de ruido, EQ, compresor, denoise |
| 3 | UI base premium | `feature/ui-foundation` | 2–3 | App bonita con medidores y controles reales |
| 4 | Voice FX | `feature/voice-fx` | 3–4 | Cambiador de voz con presets y atajos |
| 5 | Soundboard | `feature/soundboard` | 1–2 | Sonidos por tecla en Discord y en tus audífonos |
| 6 | Stream Safe | `feature/stream-safe` | 2 | Compartir pantalla con audio sin eco |
| 7 | Hardware del micrófono | `feature/mic-hardware` | 1–2 | Volumen y mute del micrófono activo; con el perfil K688, mute sincronizado y estado en la app (solo lectura) |
| 8 | IA | `feature/ai-voice` | 3–4 | DeepFilterNet + voz IA (RVC) en la GPU AMD |
| 9 | Pulido y 1.0 | `chore/release-1.0` | 2 | Instalable, perfiles, asistente, inicio con Windows |

**Total estimado:** 20–28 sesiones. El orden F6 ↔ F7 puede intercambiarse. F3 puede empezar en paralelo con F2 (sistema de diseño y componentes), pero su criterio de aceptación necesita la F2 terminada.

### Supuestos de entorno (decididos el 2026-11-10)
- El K688 va por **USB-C directo al PC**. No hay audífonos en el jack del micrófono: los audífonos están conectados al PC y son la salida principal.
- **Wave Link se desinstala**; la app lo reemplaza. No se depende de software con la misma función, solo de drivers de VB-Audio.
- WASAPI en **modo compartido** para la captura y el monitoreo (el micrófono y los audífonos siguen disponibles para otras apps) y en **modo exclusivo** solo para la salida a `CABLE Input` (decidido el 2026-11-11: es lo que evita que Discord capture la voz al compartir pantalla).
- El dueño comparte siempre **pantalla completa** en Discord, nunca una ventana: Stream Safe debe funcionar en ese caso.

### Definición de "terminado" (aplica a todas las fases)
- `cargo fmt --all --check`, `cargo test --workspace` y `cargo clippy --workspace --all-targets -- -D warnings` sin errores ni advertencias; `npm run check` sin errores.
- CI en verde (desde que exista, tarea 0.9).
- Textos nuevos en `en.json` y `es.json`.
- Rama fusionada a `development` y casillas actualizadas aquí.
- Probado a mano con el K688 real (cuando aplique).

---

## Fase 0 — Investigación y prototipos
**Objetivo:** eliminar las incógnitas técnicas antes de construir.

### Orden sugerido
0.7 y 0.9 primero (preparan el entorno); después 0.1–0.3 (hardware), 0.4–0.6 (audio) y 0.8 (IA).

### Tareas
- [x] **0.1 Descriptores USB:** volcar con `USBTreeView` los descriptores UAC (versión UAC, `bcdDevice`, terminales, Feature Units, rangos de volumen y mute) y el HID report descriptor de `MI_03` y `MI_04` → `docs/protocol-k688.md`. Documentar también `MI_01` y `MI_02`. Revisar la topología: si existe una ruta de monitoreo directo (micrófono → jack) aparecerá aquí como control estándar.
- [x] **0.2 HID pasivo:** herramienta `tools/hid-monitor` (Rust + `hidapi`, **solo lectura**) que imprime los reportes de entrada. Mapear el mute táctil y las perillas de ganancia y de audífonos. Registrar también si el mute táctil cambia el estado de mute UAC o solo deja la captura en silencio digital.
- [x] **0.3 Captura USB** _(cerrada sin captura el 2026-11-11: no se conoce software oficial para el K688 y no hace falta; el hardware queda en solo lectura y el canal vendor no se escribe)_**:** con Wireshark + USBPcap, capturar el tráfico al usar el mute y las perillas. Confirmar si Fifine tiene alguna utilidad oficial para el K688 (firmware o configuración). Si existe, capturar lo que envía; si no, dejar asentado en el protocolo que el canal vendor queda en solo lectura.
- [x] **0.4 Prototipo WASAPI** (requiere 0.7): `tools/latency-probe` que captura del K688 y reproduce en VB-Cable, en **modo compartido**. Consultar con `IAudioClient3::GetSharedModeEnginePeriod` el período mínimo real de cada dispositivo (con el driver USB Audio Class 1 de Windows es probable que no baje de 10 ms). Medir la latencia de punta a punta, incluido el buffer interno de VB-Cable, y documentar el método de medición.
- [x] **0.5 Prototipo de loopback por proceso:** capturar el audio de **un** proceso (por ejemplo, el navegador) y luego excluir uno (Discord).
- [x] **0.6 Prueba de Discord (Stream Safe):** con el prototipo de 0.4 reproduciendo tu voz en `CABLE Input` y en tus audífonos, compartir en Discord *pantalla completa* y luego *una ventana*, y anotar en cada caso si quien mira la transmisión oye: (a) las voces de la llamada, (b) tu voz por el monitoreo en la salida principal, (c) tu voz por lo que se reproduce en `CABLE Input`. Repetir con el monitoreo en una salida que no sea la principal. Hacerlo **sin Wave Link** (ya desinstalado).
- [x] **0.7 Instalar VB-Cable** y verificar que Discord lo ve como micrófono. Configurar ambos extremos a 48 kHz. Desinstalar Wave Link.
- [x] **0.8 Prototipo de voz IA** _(hecho el 2026-11-19; resultado: descartada)_**:** RVC v2 en ONNX/DirectML en la RX 9060 XT es rápido (≈ 49 ms p95 por bloque de 100 ms con 2 s de contexto, ≈ 230 ms de latencia), pero el dueño juzgó el resultado metálico y poco natural. Detalle en `docs/research/phase-8-rvc.md`.
- [x] **0.9 CI:** workflow de GitHub Actions en `windows-latest` con `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` y `npm run check`, en cada push y pull request hacia `development` y `main`.

> Las herramientas en Rust (`tools/hid-monitor`, `tools/latency-probe`) son crates binarios y se agregan a `members` en el `Cargo.toml` raíz al crearlas.

> **Cierre (2026-11-11):** Fase 0 terminada salvo la 0.8, aplazada a la Fase 8, y la 0.9, que se marca cuando el CI pase en GitHub. Prioridad acordada: primero la app funcional (Fase 1), la cadena de voz profesional (Fase 2) y la UI (Fase 3); la voz IA va después. El detalle está en `docs/research/phase-0.md`.

### Entregables
`docs/protocol-k688.md` completo para lectura, `docs/research/phase-0.md` con mediciones y conclusiones, las herramientas en `tools/` y el workflow de CI.

### Criterio de aceptación
Latencia de captura a VB-Cable **medida** y presupuesto de latencia fijado con esos datos (actualizar la propuesta y los criterios de las Fases 1 y 4); mapa de reportes HID de los controles físicos; comportamiento de Discord documentado y estrategia de Stream Safe elegida; viabilidad de RVC con DirectML decidida.

---

## Fase 1 — Motor de audio (`crates/audio-engine`)
**Objetivo:** tubería de audio en tiempo real, robusta y sin cortes.

### Tareas
- [x] **1.1 Enumeración de dispositivos:** `IMMDeviceEnumerator`; listar entradas y salidas, detectar el K688 por `VID_3142&PID_0068` y VB-Cable por nombre o ID.
- [x] **1.2 Hot-plug** _(implementado; falta la prueba manual de desenchufar)_**:** `IMMNotificationClient`; reconectar automáticamente si se desconecta el K688 o cambia el dispositivo predeterminado.
- [x] **1.3 Captura y render con WASAPI** por eventos, a 48 kHz en `f32` interno. Captura en **modo compartido** (el K688 llega como 2 canales idénticos: quedarse con uno). Salida a `CABLE Input` en **modo exclusivo**, PCM de 24 bits empaquetado, estéreo, con período de 2 ms; manejar `AUDCLNT_E_DEVICE_IN_USE` y `AUDCLNT_E_DEVICE_INVALIDATED`, y caer a modo compartido con aviso visible si el exclusivo no está disponible. El motor acepta cualquier dispositivo de captura, no solo el K688. Reutilizar lo aprendido en `tools/latency-probe`.
- [x] **1.4 Hilo en tiempo real:** MMCSS "Pro Audio", flush de denormales (FTZ/DAZ), sin asignaciones de memoria.
- [x] **1.5 Buffers lock-free:** ring buffer SPSC (`rtrb`) entre captura y render; compensación de deriva de reloj entre dispositivos (remuestreador propio de interpolación Hermite gobernado por un controlador PI sobre el nivel de la cola; no se usó `rubato`).
- [x] **1.6 Grafo de procesamiento:** trait `Processor` con `prepare(sample_rate, max_block)` (aquí se reserva la memoria), `process(&mut self, block: &mut AudioBlock)`, `reset()` y `latency_samples()`. Cadena ordenable, cambios de parámetros por mensajes lock-free (UI → audio) y medidores (audio → UI). La cadena suma la latencia declarada por cada módulo.
- [x] **1.7 `core-service`** _(implementado, con un panel mínimo en la UI; falta abrir la ventana por primera vez)_**:** API `start/stop`, selección de dispositivos y suscripción a medidores. Comandos de Tauri y eventos a ~30 Hz.
- [x] **1.8 Monitoreo básico:** segunda salida hacia un dispositivo elegido (por defecto, los audífonos del PC) para escuchar la voz procesada, con volumen e interruptor. Es un tercer reloj: necesita su propio ring buffer y compensación de deriva. Hace falta desde ya para ajustar a oído las Fases 2 y 4.
- [x] **1.9 Tests:** pruebas de la cadena con señales sintéticas (sin hardware) y un test manual documentado (abajo).

> **Estado (2026-11-11):** todas las tareas implementadas. Verificado en hardware: salida al cable en modo exclusivo sin cortes, 24 ms de latencia, monitoreo en los audífonos y detección del mute táctil (prueba del dueño), y la captura por proceso no ve la salida. El motor es supervisado: si falla la captura o el cable, reintenta solo (espera de 0,5 s a 5 s, o al instante con un aviso de dispositivos); si falla el monitoreo, la voz sigue.
>
> **Pruebas manuales pendientes** (para dar por cumplido el criterio de aceptación):
> 1. **Ventana:** `npm run tauri dev` desde `app/`. Iniciar, ver los medidores, cambiar dispositivos, mover la ganancia, activar el monitoreo, tocar el mute, cambiar el idioma, cerrar.
> 2. **Reconexión:** `target\debug\examples\passthrough.exe --seconds 180 --events-only`; desenchufar y volver a enchufar el K688. Debe aparecer `Reconnecting` y luego `Reconnected`.
> 3. **Audífonos:** lo mismo con `--monitor`, desenchufando los audífonos o cambiando la salida predeterminada. El estado debe seguir en `Running`.
> 4. **Sesión larga:** 30 minutos en una llamada de Discord, sin cortes.
>
> **Sin verificar:** la vuelta de modo compartido a exclusivo en hardware (solo se alcanza desactivando en Windows el control exclusivo de `CABLE Input`). Dato medido: si otra app tiene el cable en exclusivo, el modo compartido también falla, así que el motor queda en `Reconnecting` hasta que el cable se libera. En la compilación de lanzamiento (`panic = "abort"`), un pánico en el hilo de captura cierra la app en vez de informar el fallo.

### Criterio de aceptación
Hablando por el K688 con la cadena vacía, Discord recibe la voz por "CABLE Output" sin cortes durante 30 minutos y te escuchas por el monitoreo; al compartir pantalla completa, la voz **no** se oye por la transmisión; la latencia hasta `CABLE Input` es ≤ 25 ms (presupuesto de la Fase 0: 21 ms medidos, más unos 36 ms dentro de VB-Cable); la reconexión del USB se recupera sola.

---

## Fase 2 — Cadena de voz (`crates/dsp`)
**Objetivo:** voz "de estudio".

### Tareas
- [x] **2.1 Biquads** (RBJ cookbook): HPF, LPF, peak, shelf; suavizado de coeficientes sin "clics".
- [x] **2.2 Puerta de ruido / expansor** con histéresis, hold y modo "aprender silencio" (umbral automático).
- [x] **2.3 Denoise RNNoise** (`nnnoiseless`, Rust puro) con mezcla dry/wet. Trabaja en tramas fijas de 480 muestras: usar una cola interna preasignada y declarar los 10 ms en `latency_samples()`. Verificar que no asigna memoria al procesar.
- [x] **2.4 EQ paramétrico de 8 bandas.**
- [x] **2.5 Compresor** feed-forward (knee suave, attack, release, ratio, makeup) y reporte de reducción de ganancia.
- [x] **2.6 De-esser** (compresor en 5–9 kHz con sidechain filtrado).
- [x] **2.7 Saturación** con oversampling 2×.
- [x] **2.8 Limitador look-ahead** (techo de −1 dBFS).
- [x] **2.9 Medidores:** pico, RMS y LUFS de corto plazo.
- [x] **2.10 Presets de fábrica:** "Natural", "Podcast", "Radio", "Gaming", "Cálida".
- [ ] **2.11 Tests:** respuesta en frecuencia, estabilidad (sin NaN ni infinitos), bypass bit a bit y benchmark de CPU (`criterion`).

> **Estado (2026-11-11):** todos los módulos implementados y conectados a la app. Orden de la cadena: ganancia de entrada → reducción de ruido → puerta → EQ → compresor → de-esser → saturación → limitador → ganancia de salida, con un medidor LUFS al final. Cada módulo está siempre insertado y "activar" significa quitar el bypass. La cadena añade 12,5 ms (10 de RNNoise, 2,5 del limitador; 13,15 ms con saturación) y la latencia estimada hasta el cable queda en unos 36,5 ms. Verificado hacia el cable con los cinco presets en caliente: motor en marcha, modo exclusivo, 0 cortes.
>
> **Pendiente para cerrar la fase:**
> 1. **Afinar de oído** los presets y los valores por defecto: son puntos de partida razonados, nadie los ha escuchado. También la prueba A/B del criterio de aceptación.
> 2. **Abrir la ventana** con la cadena (`npm run tauri dev`): el panel solo se comprobó en un navegador con datos simulados.
> 3. **CPU de la cadena completa (2.11):** medidos por separado RNNoise (0,43 % de un bloque de 10 ms) y la saturación (0,24 %), en compilación de lanzamiento. Falta la medida del conjunto; no se añadió `criterion`.
>
> **Datos a tener en cuenta:** RNNoise apenas reduce el ruido blanco puro a nivel medio (≈1 dB en pruebas sintéticas; sí reduce 27–48 dB el ruido grave y el rosa). La puerta no tiene anticipación y puede recortar el arranque de palabras suaves. El limitador controla picos de muestra, no picos reales entre muestras. El fundido de bypass no compensa la latencia de RNNoise.

### Criterio de aceptación
Cadena completa < 3 % de CPU a 48 kHz; un A/B a ciegas suena claramente mejor que la señal cruda.

---

## Fase 3 — UI base premium (`app/`)
**Objetivo:** la app se ve y se siente de marca.

> **Requisitos de diseño del dueño (2026-11-11):** interfaz muy personalizada y **visual**, para configurar todo sin leer. Poco texto y pantalla despejada: perillas, faders, curvas y medidores en vez de listas de opciones y párrafos; iconos con tooltip en lugar de etiquetas largas; los ajustes avanzados, plegados hasta que se pidan. El panel actual de la Fase 1 es solo funcional y se reemplaza aquí. Además: impedir que se abran dos instancias de la app, porque competirían por el cable virtual.

### Tareas
- [x] **3.1 Sistema de diseño:** tokens (colores, tipografía, espacios), tema oscuro y claro, efecto Mica de Windows 11 (`window-vibrancy`), ventana sin bordes con barra de título propia.
- [x] **3.2 Componentes:** perilla, fader, toggle, medidor vertical (Canvas a 60 fps), tarjeta de módulo y tooltip.
- [x] **3.3 Navegación:** Inicio · Voz · Efectos · Soundboard · Mezclador · Dispositivo · Ajustes.
- [x] **3.4 Pantalla Voz:** cadena drag & drop, bypass por módulo y curva de EQ interactiva.
- [x] **3.5 Visualizadores:** forma de onda, espectro (FFT en Rust, enviado decimado) y reducción de ganancia.
- [x] **3.6 Persistencia:** ajustes y presets en `%APPDATA%/KodaFX` (JSON con versión de esquema y migraciones); exportar e importar `.fspreset`.
- [x] **3.7 Bandeja del sistema:** mute rápido, cambio de preset y salir.
- [x] **3.8 i18n completo** (en/es) con selector de idioma.

> **Estado (2026-11-14):** todas las tareas implementadas en `feature/ui-foundation`, con el estilo elegido por el dueño: **"Retro-Mod Flat"** (plano sin bordes, bloques de color sólido, sombras duras desplazadas, tipografía condensada en mayúsculas; referencias: un kit plano de audio sobre crema y otro sobre azul marino).
>
> - **Sistema de diseño** (`app/src/lib/ui/`): tokens en `tokens.css`, cinco temas (Retro Cream por defecto, Midnight Mod, Mint Soda, Sunset Tape, Mono Ink), seis acentos, animación reducida; unas 40 primitivas propias (botones, interruptores, desplegable, menú y menú contextual, tooltips, diálogos, avisos, pestañas…), 67 iconos SVG y los controles de audio (perilla, fader, medidores, espectro, forma de onda, curva de EQ arrastrable, tira reordenable). Galerías de desarrollo en `/dev/primitives` y `/dev/audio`.
> - **App:** barra de título propia, menú lateral plegable, pantallas Inicio, Voz, Dispositivo y Ajustes; Efectos, Soundboard y Mezclador muestran "próximamente" hasta sus fases. Atajos: Ctrl+M (mute), Ctrl+B (menú), Ctrl+1…7 (navegar).
> - **Backend:** ajustes en `%APPDATA%KodaFX\settings.json` (versión de esquema, migraciones, guardado automático, copia `.bak` si el archivo está dañado), presets de usuario en `presets\*.fspreset` con exportar e importar, cadena reordenable, mute por software (nunca se guarda), datos de espectro y forma de onda (`audio://visual`), bandeja del sistema traducida, cerrar a la bandeja e instancia única.
> - **Desarrollo sin Tauri:** `npm run dev` abre la app en un navegador con un backend simulado (solo en desarrollo; no entra en la compilación final).
>
> **Cambios respecto al plan:** no se usa el efecto Mica (3.1): choca con el estilo plano y opaco elegido. El espectro se calcula con `realfft` en `core-service`.
>
> **Sin verificar (requiere abrir la app real con `npm run tauri dev`):** controles de ventana y arrastre de la barra de título, bandeja y su idioma, cerrar a la bandeja, instancia única, diálogos de exportar e importar, guardado y recarga de ajustes tras reiniciar, y el consumo de CPU en reposo del criterio de aceptación. Tampoco se revisó a mano el orden de foco con teclado. Toda la revisión visual se hizo en navegador con datos simulados.
>
> **Decisiones del dueño:** texto claro sobre naranja, verde y azul (como en las referencias) y el monitoreo arranca siempre apagado al iniciar la app (no se persiste, igual que el mute por software).

### Criterio de aceptación
Toda la Fase 2 se controla desde la UI; uso de CPU de la UI en reposo < 2 %.

---

## Fase 4 — Voice FX (`crates/voice-fx`)
**Objetivo:** reemplazar Voicemod para bromear.

> **Decisiones del dueño (2026-11-14):**
> - **Pitch en Rust puro con PSOLA propio** (sin dependencia de C++): se prefiere rendimiento y baja latencia a calidad en cambios extremos. Signalsmith Stretch queda como plan B si la medición de 4.1 no convence.
> - **Posición en la cadena:** los efectos de voz van después del compresor y antes del limitador, para que reciban una voz limpia y el limitador siga protegiendo la salida.
> - **Reverb algorítmica** (red de retardos realimentados) con ajustes de fábrica, generada por código y sin archivos. La reverb por convolución con archivos del usuario pasa a la tarea 5.6.
> - **Optimización de CPU y latencia al final**, con mediciones. Las reglas del hilo de audio no se aplazan.
>
> **Estructura del crate:** `crates/voice-fx/src/pitch/` (detección de tono, PSOLA, formantes) y `crates/voice-fx/src/effects/` (robot, radio, eco, reverb). Cada efecto implementa `fs_dsp::Processor`.
>
> **Forma de trabajo:** la implementación se reparte entre dos agentes en ramas separadas con archivos disjuntos (`feature/voice-fx-pitch` y `feature/voice-fx-effects`, ambas desde `feature/voice-fx`), un tercer agente revisa cada rama y la revisión final e integración se hace en `feature/voice-fx`.

> **Estado (2026-11-15), ronda 1:** DSP de 4.1 a 4.6 implementado en `crates/voice-fx` y fusionado en `feature/voice-fx`: detector YIN, TD-PSOLA y formantes (`pitch/`); modulación en anillo, bitcrusher, radio con beep PTT, eco y reverb FDN con cuatro ajustes (`effects/`). Pasan `fmt`, `clippy` y los tests; la auditoría de tiempo real no encontró asignaciones, rutas de pánico ni realimentación inestable. Las casillas siguen sin marcar porque **nada está conectado a la app y nadie lo ha escuchado**.
>
> - **Pitch:** 40 ms de latencia añadida (justo en el presupuesto) y entre 0,4 % y 1,7 % de un bloque de 10 ms. El informe (`docs/research/phase-4-pitch.md`) lo declara prototipo: falta la prueba con voz real, sobre todo en cambios extremos y en la compensación de nivel.
> - **Pendiente para la integración (ronda 2):** el bypass de la cadena (`crates/dsp/src/chain.rs`) mezcla la señal directa sin compensar la latencia del módulo; con los 40 ms del pitch hay que resolverlo. El eco y la reverb pueden superar el nivel máximo con realimentación alta: dependen de que el limitador quede después.

> **Estado (2026-11-15), ronda 2:** los efectos están conectados de punta a punta en `feature/voice-fx` (4.8, 4.9 y 4.10 implementados): seis módulos `fx_*` como bloque fijo justo antes del limitador, apagados por defecto; diez voces de personaje más "ninguna", independientes de los presets de voz; interruptor general de efectos; pantalla Efectos con favoritos y editor por módulo; atajos globales configurables (voz siguiente y anterior, alternar efectos, mantener para efecto). Pasan `fmt`, `clippy`, los tests y `npm run check`. Las casillas siguen sin marcar porque **nadie lo ha escuchado con voz real** y los atajos y la ventana real de Tauri no se han probado a mano.
>
> - **Bypass con latencia:** se descartó retrasar la señal directa (producía un corte a silencio al activar y un salto al terminar de desactivar). Ahora el módulo con latencia se alimenta sin sonar hasta llenar su retardo y después se funde; al desactivar se funde directo a la señal sin retardo.
> - **Pendientes menores:** "mantener para efecto" apaga los efectos al soltar aunque ya estuvieran encendidos antes de pulsar; al grabar un atajo, Ctrl+Esc se guarda como combinación y Tab queda capturado; no se pueden guardar voces propias; la acción `tooltip` puede entrar en bucle si el texto cambia con el tooltip abierto (`tooltip-state.svelte.ts`).
> - **Correcciones tras la primera escucha (2026-11-15):** el cambiador de tono ya no deja pasar la voz sin transformar en los tramos no sonoros ni al empezar a hablar (los sintetiza con un periodo fijo de 160 Hz y mantiene el último periodo 80 ms); la latencia sigue en 40 ms. En la interfaz: tarjetas de efectos de alto fijo con sección expandible, paneles de control iguales con botón de información, interruptores centrados, arrastre de perillas con las funciones de cursor de Tauri en lugar del bloqueo web, y navegación entre pantallas sin transiciones apiladas. **Sin verificar:** el resultado al oído y el arrastre de perillas en la ventana real.

> **Estado (2026-11-15), ronda 3:** vocoder de canales (16 a 32 bandas, portadora interna, sin latencia) y auto-tune por escala (40 ms de latencia) implementados en `crates/voice-fx` y conectados como `fx_vocoder` y `fx_autotune`; el bloque fijo queda auto-tune, tono, vocoder, anillo, bitcrusher, radio, eco, reverb. Dos voces de fábrica nuevas (`synth`, `tuned`), voces propias del usuario (guardar, renombrar, borrar, en archivos `.fscharacter`), y corregidos "mantener para efecto", la grabación de atajos y el bucle del tooltip. Mediciones en `docs/research/phase-4-vocoder-autotune.md`. Con auto-tune y tono activos a la vez la latencia añadida es de 80 ms (la interfaz lo avisa). **Sigue sin escucharse con voz real**; el auto-tune solo se probó con tonos sintéticos.

### Tareas
- [x] **4.1 Pitch shift** en tiempo real, de −12 a +12 semitonos. Empezar midiendo la latencia y la calidad de Signalsmith Stretch (MIT, vía binding C++ con `cc`) con bloques cortos frente a un PSOLA propio, y elegir con esos datos: la configuración por defecto de Signalsmith usa bloques largos, pensados para música.
- [x] **4.2 Formantes** independientes del pitch (envolvente espectral por LPC o cepstrum).
- [x] **4.3 Robot / Dalek** (modulación en anillo + bitcrusher).
- [x] **4.4 Radio / teléfono / walkie** (paso banda + distorsión + estática + "beep" de PTT).
- [x] **4.5 Reverb algorítmica** (red de retardos realimentados, sin archivos) con ajustes de fábrica: cueva, catedral, baño, sala. _(Antes: convolución con IRs incluidas; cambiado el 2026-11-14.)_
- [x] **4.6 Delay / eco** con feedback y ping-pong.
- [x] **4.7 Vocoder** (16–32 bandas con portadora interna) y **auto-tune** (detección YIN + corrección a escala).
- [x] **4.8 Presets de personajes:** ardilla, gigante, demonio, alien, fantasma, robot, niño, anciano, radio, megáfono… con iconos.
- [x] **4.9 Atajos globales** (`tauri-plugin-global-shortcut`): cambiar preset, "mantener para efecto" y bypass total.
- [x] **4.10 Pantalla Efectos:** cuadrícula de voces con vista previa en vivo, favoritos y editor de preset (combinar módulos).

### Criterio de aceptación
Cambio de preset sin cortes (crossfade); latencia agregada por el pitch shift dentro del presupuesto fijado tras la medición de 4.1 (referencia inicial: ≤ 40 ms).

---

## Fase 5 — Soundboard (`crates/soundboard`, crate nuevo)
> La decodificación lee archivos, así que va en un crate propio: `dsp` y `voice-fx` son DSP puro, sin I/O. Los archivos se decodifican fuera del hilo de audio; el hilo de audio solo lee buffers ya cargados.

> **Estado (2026-11-15):** 5.1 a 5.5 implementadas y fusionadas en `development` (la 5.6 queda pendiente; el aviso de realimentación de 5.5 no se hizo). Crate `fs-soundboard` (decodificador con `symphonia`, reproductor de 16 voces sin asignaciones en el hilo de audio), mezcla después de la cadena de voz hacia el cable y el monitoreo con volúmenes separados (`PostChainSource` en `audio-engine`, recorte suave sin latencia sobre la suma, ducking opcional), biblioteca en disco con rutas a los archivos del usuario, atajo global por sonido y pantalla Soundboard. Límites: 128 sonidos, 60 s por sonido, 256 MiB en total. Pasan `fmt`, `clippy`, los tests y `npm run check`. Las casillas siguen sin marcar porque **nadie lo ha oído en Discord ni en auriculares** y no se probó la ventana real (diálogo de archivos, arrastrar archivos, atajos).
>
> - **Cambio en el motor:** los buffers internos y el transporte hacia cable y monitoreo pasan a ser estéreo, y el volumen de monitoreo de la voz se aplica antes del buffer. Hay que repetir la prueba básica de la Fase 1 con dispositivos reales.
> - **Limitaciones conocidas:** sin fundido en el punto de bucle; un MP3, OGG o FLAC truncado justo en un límite de paquete se carga como un archivo más corto.

### Tareas
- [x] **5.1 Decodificación** WAV/MP3/OGG/FLAC (`symphonia`), precargados y resampleados a 48 kHz.
- [x] **5.2 Reproductor polifónico** mezclado en el micrófono virtual **y** en tu monitoreo; volumen por sonido; modos uno, repetir y detener.
- [x] **5.3 Ducking** de la voz mientras suena un sonido (opcional).
- [x] **5.4 Atajos por sonido** y pantalla Soundboard (cuadrícula, arrastrar archivos, recortar inicio y fin).
- [ ] **5.6 Reverb con archivos del usuario (opcional):** cargar una respuesta de impulso propia (WAV) y aplicarla por convolución particionada (`realfft`). La app no incluye ni distribuye archivos: el usuario elige los suyos. La lectura del archivo usa el decodificador de 5.1, fuera de `voice-fx`, que solo recibe las muestras ya cargadas.
- [x] **5.5 Monitoreo, pulido** _(hecho salvo el aviso de realimentación, que queda pendiente)_**:** mezcla de monitoreo independiente (voz y soundboard con volúmenes separados) y aviso de realimentación. El monitoreo básico ya existe desde la tarea 1.8.

### Criterio de aceptación
Los sonidos se oyen en Discord y en tus audífonos.

---

## Fase 6 — Stream Safe (`crates/routing`)
**Objetivo:** compartir pantalla con audio sin que nadie se escuche a sí mismo, ni tú.

> Resultado de la Fase 0: la voz hacia el micrófono virtual queda resuelta desde la Fase 1 con el **modo exclusivo** en `CABLE Input` (Discord no la capta al compartir pantalla completa; confirmado en una llamada real). Lo que queda para esta fase es el **monitoreo**: va a los audífonos en modo compartido y Discord sí lo capta al compartir pantalla completa. El dueño comparte siempre pantalla completa, así que "compartir una ventana" no es una solución.

> **Ronda 1 (2026-11-16, en curso):** implementación de la lista de sesiones, asistente, modo transmisión e indicador en `feature/stream-safe`. Se consultan sesiones reales e iconos, pero las notificaciones de nuevas sesiones, los cambios físicos de dispositivos, el monitoreo al oído y la ventana real de Tauri siguen pendientes de prueba; las casillas permanecen abiertas. La propiedad de Windows «Escuchar este dispositivo» se informa como desconocida: no se encontró una lectura documentada fiable. La activación automática para todas las transmisiones de Discord tampoco se ha establecido con una API local documentada.

> **Ronda 2 (2026-11-16):** enrutamiento por app en `feature/app-routing` (detalle en `docs/research/phase-6-routing.md`). Funciona en esta máquina (Windows 11 build 26100, variante `21h2`): pruebas reales de la política y prueba de extremo a extremo con Chrome. La variante `downlevel` (Windows 10) no se ha probado. Revisión de la ronda 1: 6.2 y 6.6 se cumplen (el dueño ya usa el mezclador real con hallazgos reales); 6.4 sigue abierta porque «Escuchar este dispositivo» no se puede leer.

### Tareas
- [ ] **6.1 Loopback por proceso** — **aplazada**: solo servía para alimentar la mezcla Stream (6.5), que no se implementa. (`ActivateAudioInterfaceAsync` + `AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK`), en modo incluir y en modo excluir árbol de procesos.
- [x] **6.2 Lista de apps con audio** (`IAudioSessionManager2`) con icono, nombre y nivel en vivo.
- [x] **6.3 Enrutamiento por app:** asignar el dispositivo de salida de cada app (API de política de audio usada por Windows/EarTrumpet). Aislar el código no documentado detrás de un trait, con alternativa manual si falla. Hecho: `AppRoutePolicy` + `RouteWorker` en `crates/routing`, selector por tarjeta, «Restablecer todo» con confirmación y alternativa manual (`ms-settings:apps-volume`).
- [x] **6.4 Asistente Stream Safe:** detectar la configuración riesgosa (salida al cable en modo compartido, Discord con salida en un dispositivo virtual, monitoreo activo, o "Escuchar este dispositivo" activo) y ofrecer arreglarla con un clic. Incluye, con **prioridad baja**, un **modo transmisión** (botón y atajo global) que silencia el monitoreo y el soundboard local mientras se comparte pantalla; investigar si se puede activar solo al detectar que Discord está transmitiendo. El dueño considera aceptable que el monitoreo se oiga en la transmisión (decisión del 2026-11-11): es una mejora, no un requisito. **Hecho (2026-11-18):** «Escuchar este dispositivo» se lee en solo lectura (K688 y `CABLE Output`; clave no documentada aislada en `crates/routing/src/listen.rs`) y el arreglo abre la pestaña Grabación; el modo transmisión queda **manual** (no hay forma local documentada de detectar que Discord transmite): botón en la barra de título, casilla en la bandeja y atajo global.
- [ ] **6.5 Mezcla Stream opcional** (para OBS): solo las apps elegidas. Requiere un **segundo cable virtual** (VB-Cable A+B); sin él, la opción aparece deshabilitada con la explicación. **Estado: opción mostrada deshabilitada**, con la explicación y la detección del segundo cable; sin captura ni mezcla. OBS ya captura por app con «Captura de audio de aplicación».
- [x] **6.6 Indicador** en la UI: "Stream Safe ✓ / ⚠" con el motivo.

### Criterio de aceptación
Prueba real con amigos: compartir pantalla con audio de un video o juego, sin eco de sus voces ni de la tuya.

---

## Fase 7 — Hardware del micrófono (`crates/mic-device`)
> La app funciona con cualquier micrófono; el Fifine K688 es un perfil de modelo opcional (`MicProfile::FifineK688`). Las tareas marcadas «perfil K688» solo se activan cuando el micrófono activo se detecta como K688. El alcance depende de lo descubierto en la Fase 0. Se asume **solo lectura**: la app funciona completa aunque el micrófono no exponga nada más que audio.

### Tareas
- [x] **7.1 Volumen y mute de captura del micrófono activo** (cualquiera) por UAC (`IAudioEndpointVolume`), sincronizados con la UI. Vive en la raíz de `crates/mic-device`. **Hecho (2026-11-18):** `crates/mic-device` + servicio en `core-service`; nivel (rango del K688: 0–16 dB) y mute de Windows en la tarjeta de ganancia, sincronizados en ambos sentidos.
- [x] **7.2 (Perfil K688) Lectura HID** de los controles físicos (mute táctil y perillas, si se reportan) → eventos en `core-service`. **Descartada (2026-11-18):** la Fase 0 comprobó que el K688 no envía reportes HID por el mute ni por las perillas; no hay nada que leer.
- [x] **7.3 (Perfil K688) Mute sincronizado:** el mute táctil también silencia el micrófono virtual. Se detecta por **silencio digital en la captura** (única vía, según la Fase 0: el mute táctil no cambia el estado UAC ni envía reportes HID). La app refleja el mute físico, pero no puede controlarlo. **Hecho (2026-11-18):** con el mute (táctil o de la app) la voz al cable queda en silencio con fundidos y sin colas de efectos; opción «Soundboard con el micrófono silenciado». Falta la prueba en Discord.
- [x] **7.4 Pantalla Dispositivo:** micrófono activo con su nombre real (hecho: tarjeta genérica con extras del perfil K688), estado, firmware o serial (si el modelo lo expone), ganancia con "zona verde" guiada y pruebas de controles. **Hecho (2026-11-18):** detalles del dispositivo (VID:PID, serial, firmware, formato, perfil; verificados con el K688 real), prueba guiada de controles y pantalla compacta con secciones plegables.
- [x] **7.5 (Opcional, perfil K688) Jack de audífonos del K688:** ofrecerlo como salida de monitoreo y controlar su volumen. Hoy no se usa: no hay audífonos conectados al micrófono. **Descartada (2026-11-18):** no hay audífonos en el jack del micrófono; queda en el backlog si cambia.
- [x] **7.6 (Condicional, perfil K688) Escritura en el canal vendor:** encender el LED desde la app u otros comandos, en un modo experto oculto con confirmación explícita. **Solo** si la tarea 0.3 encontró una referencia oficial y los comandos están documentados en `docs/protocol-k688.md`. Si no, se descarta. **Descartada (2026-11-18):** no existe software oficial del que capturar comandos.

### Criterio de aceptación
El estado de mute nunca se desincroniza entre el micrófono, la app y Discord. La dirección app → LED queda fuera del criterio.

---

## Fase 8 — IA (reducida a denoise de alta calidad)
**Objetivo:** denoise de alta calidad. La voz IA se probó y se descartó (ver tareas 0.8 y 8.3–8.5).

### Tareas
- [ ] ~~**8.1 ONNX Runtime**~~ **Descartada (2026-11-19):** implementada y medida (DirectML funciona en la RX 9060 XT), pero sin la voz IA no tiene uso y añadía ~23 MB al ejecutable, `DirectML.dll` y el runtime de Visual C++. No se fusionó; documentado en `docs/research/phase-8-runtime.md`.
- [x] **8.2 DeepFilterNet 3** como denoise "Alta calidad" (alternativa a RNNoise), con medición de latencia y CPU. Evaluar primero el crate nativo `deep_filter` (Rust, inferencia en CPU con `tract`): si sirve, no depende de 8.1 y esta tarea puede adelantarse a la Fase 2. **Hecho (2026-11-19):** `crates/denoise-hq` con `deep-filter-rt` (CPU, `tract`), motor «Alta calidad» en el módulo Denoise; ≈ 2 % de un núcleo, 50 ms de latencia, ~10 dB más de reducción de siseo que RNNoise en pruebas sintéticas. Detalle en `docs/research/phase-8-deepfilter.md`.
- [ ] ~~**8.3 Voz IA (RVC v2)**, **8.4 Gestor de modelos**, **8.5 UI «Voces IA»**~~ **Descartadas (2026-11-19):** la exportación a ONNX y la inferencia por bloques se probaron con un modelo real y la voz del dueño (tarea 0.8). Aun corrigiendo el pipeline (relleno del tono no sonoro, recuperación con `.index`, nivel), el resultado sonaba metálico, robótico y poco parecido al personaje, con ≈ 230 ms de retraso. Decisión del dueño: en lugar de voces IA, ampliar los efectos ajustables y crear un catálogo de efectos.
- [x] **8.6 Catálogo de efectos (`feature/effects-market`, `fix/effects-catalog-layout`, `refactor/catalog-card-tile`):** modal de catálogo a dos columnas (~92 % × 88 % del área de pantalla, cabecera limpia solo con título **Catálogo de efectos** / **Effects Catalog** y cierre) que sustituye la hoja anterior de añadir efecto (`EffectsMarketModal`, compartiendo `CardTile` y `CardGrid` con `FxModulesSection`, `FxModuleControls` compartido con `FxModuleCard` y metadatos en `fx-catalog.js`): buscador en tiempo real, filtros multiselección en popover (`Categorías`: Voz, Ambientes, Retro & Radio, Fun; `Estado`: Favoritos, En uso, No agregados; `Ordenar`), tarjetas con estado rayado diagonal (`muted`) sin etiqueta `En uso` para los efectos ya activos y favoritos persistentes, e inspector derecho en vivo con controles reales del efecto, información (`InfoPopover`), escucha de monitoreo (`headphones`) y botón `Agregar`/`Quitar` con persistencia de ajustes hasta restablecer o quitar. La ampliación de nuevos efectos DSP por categoría continúa en esta fase.
- [x] **8.7 Ampliación del catálogo de efectos (16 nuevos módulos DSP, 25 en total, `feature/effects-catalog-16`):** 16 procesadores DSP en tiempo real sin asignaciones en el hilo de audio (`crates/voice-fx`), conectados en orden natural antes del limitador (`crates/core-service`, `crates/dsp` con `MAX_CHAIN_SLOTS = 64`), con iconos Retro-Mod, metadatos del catálogo, controles primarios/avanzados y localización completa (`en`/`es`): **Voz:** Armonizador (`fx_harmonizer`), Doblador / Chorus (`fx_chorus`), Susurro (`fx_whisper`), Distorsión (`fx_distortion`); **Ambientes:** Audio 8D (`fx_spatial_8d`), Bajo el agua (`fx_underwater`), Reverb mágica / Shimmer (`fx_shimmer`), Eco inverso (`fx_reverse_echo`); **Retro & Radio:** Cinta Vintage VHS/Vinilo (`fx_vintage_tape`), Mala señal / Packet Loss (`fx_packet_loss`), Barrido Cyber Flanger/Phaser (`fx_cyber_sweep`); **Fun:** Ventilador / Tremolo (`fx_tremolo`), Censura / Bleep con disparo al mantener y atajo global (`fx_bleep`), Tartamudeo / Stutter (`fx_stutter`), Mareado / Vibrato (`fx_wobble`), Sinte 8-bit (`fx_voice_synth`). Los presets de personajes usando los nuevos efectos vienen a continuación.

### Criterio de aceptación
El denoise «Alta calidad» quita el siseo de fondo de forma audible respecto a RNNoise sin cortes ni artefactos, dentro del presupuesto de CPU. La voz IA queda fuera del alcance de la 1.0.

---

## Fase 9 — Pulido y 1.0
### Tareas
- [x] **9.1 Asistente de primer uso:** detectar el K688, instalar o verificar VB-Cable, medir el ruido de la habitación, elegir preset y configurar Discord (guía con capturas). **Hecho (2026-11-24, `pull/first-run-489e8a`):** revisión de componentes (VB-Cable con instalación guiada y reinicio, micrófono con espera de conexión en caliente, salida de monitoreo), configuración rápida (micrófono, ruido con «aprender silencio» de la puerta, preset, guía de Discord ilustrada sin capturas) y recorrido guiado; progreso persistente y reanudable, «Repetir configuración» y «Repetir recorrido» en Ajustes › Acerca de.
- [x] **9.2 Perfiles por app:** cambiar de preset al detectar un proceso (por ejemplo, `VALORANT.exe`).
- [x] **9.3 Inicio con Windows** (minimizado en la bandeja) y retomar el último estado.
- [x] **9.4 Robustez:** registros rotativos (`tracing`), recuperación de fallos del motor y reporte local de errores.
- [ ] **9.5 Rendimiento:** perfilado y presupuesto final (motor < 5 % de CPU sin IA).
- [x] **9.6 Instalador** NSIS (Tauri bundler), icono y marca "Koda FX". **Hecho (2026-11-24, `chore/nsis-installer`):** solo NSIS, por usuario sin administrador, inglés/español con selector, menú Inicio + escritorio opcional, WebView2 por bootstrapper, imágenes del asistente desde el icono y hook que borra `%APPDATA%\KodaFX` solo si se marca «Eliminar datos». Sin redistribuible de VC++ ni recursos extra. Detalle en `docs/installer.md`.
- [x] **9.6b Koda FX Setup (instalador con la marca)** **Hecho (2026-11-24, `feature/branded-setup`):** app Tauri 2 en `tools/setup` que lleva el NSIS dentro y lo maneja en silencio (`/S /D=`) con UI propia en `app/src/setup` (sistema de diseño e i18n compartidos): bienvenida con Koda animado, opciones, progreso, listo, mantenimiento (actualizar, reparar, versión anterior con aviso, abrir, desinstalar conservando o borrando datos), cierre ordenado de la app abierta (`--quit`), cancelación con vuelta atrás, errores con reintento y registro, y NSIS clásico si falta WebView2. Un solo comando: `scripts/build-setup.ps1`. Detalle en `docs/installer.md`.
- [ ] **9.7 Documentación de usuario** en `docs/user-guide.md` (es/en).
- [ ] **9.8 Release:** fusionar `development` → `main`, etiqueta `v1.0.0`.

### Criterio de aceptación
Una semana de uso diario sin fallos.

---

## Después de la 1.0 (backlog)
- Mezclador completo por app (canales Sistema, Juego, Navegador, Música y Chat; mezclas Monitor y Stream), con los cables virtuales adicionales que requiera.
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
| 2026-11-10 | — | Revisión de la documentación: propuesta alineada con los ADRs, sin Wave Link, WASAPI compartido, monitoreo por los audífonos del PC (adelantado a 1.8), hardware en solo lectura, crates `soundboard` y `voice-ai`, CI y prototipo de RVC agregados a la Fase 0 | Empezar la Fase 0 (tareas 0.7 y 0.9, luego 0.1 y 0.2) |
| 2026-11-10 | 0 | `tools/hid-monitor` (solo lectura) y `tools/latency-probe` (WASAPI compartido), workflow de CI, descriptores HID documentados. Medido: período fijo de 10 ms en modo compartido en todos los dispositivos; fabricante del chip MV-SILICON | Instalar VB-Cable y quitar Wave Link (0.7); mapear mute y perillas con `hid-monitor`; correr `latency-probe run`; volcar descriptores UAC con USBTreeView |
| 2026-11-11 | 0 | VB-Cable instalado y Wave Link fuera. Medido: mute y perillas no emiten HID; micrófono mono, UAC 1, firmware 1.00; 22,6 ms hasta `CABLE Input` en bajo período; VB-Cable agrega 61–73 ms; loopback por proceso viable (`tools/loopback-probe`). Ramas de documentación y Fase 0 fusionadas a `development` | Rama nueva para cerrar la Fase 0: `mute-watch` tocando el mute, bajar la latencia de VB-Cable y medir, nodo compuesto en USBTreeView (0.1), prueba de Discord (0.6), prototipo RVC (0.8) y primer push para el CI (0.9) |
| 2026-11-11 | 0 | Mute táctil = silencio digital (sin cambio UAC ni HID). Topología USB documentada (hay monitoreo directo por hardware). Discord capta la salida compartida al cable al compartir pantalla completa; con **modo exclusivo** en `CABLE Input` no la capta (confirmado en llamada real) y el retardo del cable baja a ~36 ms. Regla de modos de WASAPI actualizada en `AGENTS.md` | Fusionar y hacer push (CI, 0.9); decidir 0.8 (RVC); empezar la Fase 1 en `feature/audio-engine` |
| 2026-11-11 | 0 / 1 | Fase 0 cerrada y subida a GitHub; CI en verde (0.9). Voz IA (0.8) aplazada a la Fase 8. Fase 1: contrato `Processor`/`AudioBuffer`, cadena reordenable con bypass sin clics, parámetros, suavizado y medidores en `crates/dsp`; motor WASAPI en `crates/audio-engine` (captura compartida, cable exclusivo, monitoreo, deriva, mute táctil) con ejemplo `passthrough` | Probar el monitoreo con `--monitor`; después 1.2 (reconexión) y 1.7 (`core-service` + Tauri) |
| 2026-11-11 | 1 | Monitoreo y mute táctil verificados por el dueño. Motor supervisado con reconexión automática y avisos de dispositivos (`IMMNotificationClient`); el monitoreo ya no puede cortar la voz. `AudioService` en `core-service`, comandos y eventos de Tauri, y panel mínimo funcional (en/es). Rama `feature/audio-engine` fusionada a `development` | Pruebas manuales de la Fase 1 (ventana, desenchufar, 30 min en Discord); después la Fase 2 (cadena de voz) en `feature/voice-chain` |
| 2026-11-11 | 2 | Corregido: el motor ya no elige `CABLE Output` como micrófono automático. Fase 2 implementada en `feature/voice-chain`: biquads, EQ de 8 bandas, puerta con "aprender silencio", compresor, de-esser, saturación con sobremuestreo, limitador, RNNoise (10 ms), medidor LUFS; registro de parámetros, presets de fábrica, medidores y panel generado (en/es) | Probar la app y afinar de oído; repetir las pruebas de reconexión con la app cerrada; fusionar a `development`; después la Fase 3 (UI visual) |
| 2026-11-14 | 3 | Presets de fábrica reajustados para que se diferencien ("Radio" pasa a llamarse "Locutor"). Fase 3 implementada en `feature/ui-foundation`: sistema de diseño Retro-Mod Flat con cinco temas, primitivas y controles de audio propios, estructura de la app y pantallas Inicio, Voz, Dispositivo y Ajustes; backend de persistencia, presets de usuario, cadena reordenable, mute, visualizadores, bandeja e instancia única | Probar la app real (ventana, bandeja, guardado, CPU); decidir contraste de texto y monitoreo al inicio; commit y fusión a `development`; después la Fase 4 (cambiador de voz) |
| 2026-11-14 | 3 / 4 | Correcciones visuales de la Fase 3 (texto claro sobre colores, monitoreo siempre apagado al iniciar, paneles de información, lecturas de ancho fijo, perillas con cursor bloqueado, fundido único al cambiar de tema, contraste de tarjetas anidadas, menú lateral, área de scroll, menú contextual propio). Decisiones de la Fase 4: PSOLA en Rust, reverb algorítmica, efectos entre compresor y limitador | Fusionar `feature/ui-foundation` a `development`; crear `feature/voice-fx` con el esqueleto del crate; primera ronda en paralelo: pitch (4.1, 4.2) y efectos simples (4.3 a 4.6) |
| 2026-11-15 | 4 | Ronda 1 de la Fase 4: pitch y formantes (Codex) y efectos (Antigravity) en ramas y carpetas separadas, revisados y fusionados en `feature/voice-fx` | Ronda 2: conectar los efectos a la cadena (ranura entre compresor y limitador, parámetros, bypass con latencia), presets de personajes, pantalla Efectos y atajos globales; escuchar con voz real |
| 2026-11-15 | 4 | Ronda 2 de la Fase 4 (Antigravity): efectos conectados a la cadena como bloque fijo antes del limitador, voces de personaje, interruptor general, pantalla Efectos y atajos globales. Revisión: se sustituyó el bypass con señal directa retrasada por una fase de calentamiento del módulo, y se corrigió una errata en `es.json`. Fusionado en `feature/voice-fx` | Probar con voz real en `npm run tauri dev`: las diez voces, cambios entre voces, atajos con la ventana sin foco; ajustar valores de las voces; después ronda 3 (4.7 vocoder y auto-tune, guardar voces propias) y fusión a `development` |
| 2026-11-15 | 4 | Correcciones tras probar con voz real: fuga de voz sin efecto en el cambiador de tono (Codex) y pulido de la pantalla Efectos, interruptores, cursor de las perillas y navegación (Antigravity). Revisado y fusionado en `feature/voice-fx` | Volver a escuchar: inicio de frases con voces de tono, consonantes y ruido de fondo; probar perillas y cambio rápido de pantallas en la ventana real; después ronda 3 (4.7 y voces propias) |
| 2026-11-15 | 3 / 4 | Pulido de interfaz (subagente Sonnet 5.5): descripciones de información con Callout (`InfoPopover`), color de acento personalizado, fila superior de Inicio compacta, relleno de barras con margen y radio concéntrico (`meterShape.ts`), medidor de nivel con escala fuera de la barra. Fusionado en `feature/voice-fx` | Revisar a ojo en los cinco temas y en la ventana real; el diálogo nativo de color no se probó |
| 2026-11-15 | 4 | Ronda 3 (subagentes Sonnet 5.5): vocoder, auto-tune, voces propias y detalles menores; revisado y fusionado en `feature/voice-fx`. En paralelo, Fase 5 (Soundboard) encargada a Codex en el worktree `Fifine-K688-Software-soundboard`, rama `feature/soundboard` | Escuchar todas las voces con voz real y ajustar valores; revisar y fusionar `feature/soundboard`; fusionar `feature/voice-fx` en `development` |
| 2026-11-15 | 4 / 5 | Fase 4 fusionada en `development` (sin validar al oído; casillas sin marcar). La Fase 5 encargada a Codex quedó parcial y sin integrar: decodificador, biblioteca y prototipos; `fs-soundboard` no compila sus pruebas y la app no reproduce sonidos. Guardada como punto de control en `feature/soundboard`, sin fusionar | Completar la Fase 5 (reproductor, mezcla en el motor, comandos Tauri, atajos, pantalla); escuchar las voces de la Fase 4 con voz real |
| 2026-11-15 | 5 | Fase 5 completada con subagentes Sonnet 5.5 sobre el trabajo parcial de Codex: reproductor y mezcla en el motor, servicio, comandos Tauri, atajos por sonido y pantalla Soundboard. Fusionada en `development`; worktrees eliminados | Probar en la ventana real: voz y monitoreo (Fase 1), sonidos en Discord y auriculares, arrastrar archivos, atajos; escuchar las voces de la Fase 4; después 5.6 o Fase 6 |
| 2026-11-15 | 5 | Sonidos largos en el soundboard (subagente Sonnet 5.5): los de más de 60 s se aceptan, se cargan al pulsarlos y se liberan tras 10 minutos sin uso; tope de 15 minutos por sonido y 1 GiB en memoria. Fusionado en `development` | Medir cuánto tarda en arrancar un MP3 largo real y revisar la pantalla con un sonido largo; no se verificó en el navegador ni en la ventana real |
| 2026-11-15 | 4 | Rehecho de voces y pantalla Efectos (subagente Sonnet 5.5, `feature/voice-ux`): las voces integradas se pueden editar, renombrar y eliminar (sobrescritura en `characters/factory/` y lista de ocultas; "Restaurar voces de fábrica"); modelo editar y guardar (la voz activa pasa a "modificada" con Guardar, Revertir y Guardar como nueva; lo no guardado no se restaura al iniciar); voces `high` y `deep`; sin estática en ninguna voz de fábrica; tarjetas compactas; la cadena de FX muestra solo los efectos en uso con un panel para añadir | Escucharlo con voz real |
| 2026-11-15 | 2 | Voz: la pantalla muestra solo los filtros en uso, con panel "Añadir filtro" y acción de quitar (el limitador es obligatorio); presets con supresión de ruido más profunda (30 dB natural/cálido, 40 dB podcast/radio). Sin escuchar con voz real | Escuchar los presets con el micrófono real; valorar DeepFilterNet (8.2) si aún queda siseo |
| 2026-11-15 | 3 / 5 | Tarjetas compactas (subagente Sonnet 5.5, `feature/compact-cards`): un solo componente (`CardTile` + `CardGrid`) para voces, presets y sonidos con sus mosaicos de añadir; arrastrar para reordenar y favoritos en el soundboard; diálogo "Editar apariencia" (nombre, color, icono) con capa de apariencia en las preferencias de la interfaz; el limitador ya se puede quitar (con aviso). Probado en el navegador con el backend simulado, sin la ventana real | Revisar a ojo en los cinco temas y en la ventana real (arrastre, menú, aviso del limitador) |
| 2026-11-15 | 4 | Calidad del cambio de tono: la causa del sonido metálico y ondulante era el detector, que bajaba una octava cuando los pulsos de la voz alternan de fuerza. Corregido el umbral de selección del periodo y el límite de sonoridad; la ondulación medida baja de 5,4–7,0 dB a 1,9–3,1 dB y el residuo de 20–52 % a 1–2 %. Se descartó rehacer PSOLA y Signalsmith. Detalle en `docs/research/phase-4-pitch.md` | Escuchar con voz real las voces de tono (aguda, grave, ardilla, gigante); si queda zumbido en consonantes, revisar el periodo fijo de 160 Hz para tramos no sonoros; reajustar valores de las voces |
| 2026-11-16 | 4 / 1 | Tras la escucha del dueño (subagentes Opus 5.5): los sonidos sin tono ya no se convierten en zumbido en las voces de tono (camino de ruido propio en PSOLA); voces de tono reajustadas para que sean extremas y distintas; `ghost` rediseñado; vocoder con portadora plana, filtros de cuarto orden y portadora de ruido en fricativas; `tuned` pasa a pentatónica (tonalidad y escala sí llegaban al DSP). Monitoreo: corregido el lazo de deriva de reloj (cortes) y el recorte duro con ganancia alta; la perilla muestra dB. Ramas fusionadas borradas y `development` subido a GitHub | Escuchar: eses en voces de tono, voces nuevas, `synth` y `ghost`; monitoreo a 0 dB; valorar aplicar al cable el arreglo del lazo de deriva y subir el tope de 8 kHz del vocoder |
| 2026-11-16 | 6 | Ronda 1 en `feature/stream-safe`: sesiones de reproducción con notificaciones, niveles e iconos; asistente conservador, modo transmisión y atajo, mezclador e indicador. Se consultaron sesiones reales, sin llamada de Discord ni verificación de audio al oído | Completar verificación de la ventana real, notificaciones y reconexión de dispositivos; probar llamada y pantalla compartida con el dueño |
| 2026-11-16 | 6 | Pulido del mezclador: hallazgos y acciones agrupadas, tarjetas con dispositivo y control de comunicaciones, sesiones del sistema agrupadas y textos en inglés y español. Revisado en navegador con backend simulado a 980 px en temas claro y oscuro; comprobaciones de UI y pruebas focalizadas correctas | Revisar en la ventana Tauri con dispositivos reales, accesibilidad y los demás temas |
| 2026-11-16 | 6 | Pulido de Stream Safe y mezclador. Causas: la salida predeterminada salía «desconocida» porque toda salida que no fuera un cable conocido se trataba como desconocida; la de comunicaciones y la enumeración, porque `sessions_complete` estaba fijado en falso. Ahora los roles se leen con `GetDefaultAudioEndpoint` en el hilo del worker, «desconocido» solo aparece si la llamada falla (con el código de error), un punto o sesión ilegible se omite y se nombra en vez de anular toda la lista, y Escuchar este dispositivo queda como nota informativa (propiedad no documentada). UI: hallazgos por fila agrupados por destino y severidad (info, aviso, problema), estado «todo en orden», tarjetas de sesión con nombre descriptivo, estrella de app de comunicación y una sola tarjeta de sonidos del sistema; píldora de la barra igual a las demás. Verificado en esta máquina: roles resueltos (comunicaciones apunta a CABLE Input, hallazgo real) y enumeración completa; UI revisada con el backend simulado a 980 px en los cinco temas | Revisar el mezclador en la ventana Tauri real; cambiar el dispositivo de comunicaciones predeterminado de Windows a los audífonos |
| 2026-11-16 | 6 | Ronda 2 en `feature/app-routing`: enrutamiento por app sobre `IAudioPolicyConfig` (no documentada; declaración según EarTrumpet, MIT), aislado en `crates/routing` tras `AppRoutePolicy` con hilo propio, tiempo límite de 3 s y paso a «no soportado» ante cualquier fallo. `E_INVALIDARG` significa proceso sin audio, no fallo de la API (medido). Comandos y eventos en Tauri, selector de salida por tarjeta, «Restablecer todo», estado no soportado con pasos manuales, opción Mezcla Stream deshabilitada y aviso nuevo `app_routed_virtual`. Defecto de la ronda 1 corregido: `CABLE In 16ch` se trataba como salida física. Verificado: pruebas reales en la build 26100 y Chrome enviado a otra salida y devuelto; UI con backend simulado en temas claro y oscuro. Prueba de `ClearAll` no ejecutada (borraría rutas de todas las apps) | Probar en la ventana real: mover una pestaña a otra salida y volver, «Restablecer todo», y comparar con el Mezclador de volumen de Windows; llamada y pantalla compartida con Discord |
| 2026-11-16 | 6 | Pantalla «Mixer» renombrada a «Stream Safe» porque no mezcla nada: frase de propósito visible, secciones «Revisión de la configuración» y «Apps con audio» con explicación a la vista, la estrella explicada como app de llamadas, el cambio de salida pasa del selector siempre visible al menú ⋯ («Reproducir en», con los cables virtuales bajo su propio encabezado), tarjeta de Koda FX como «Tu voz procesada», «Restablecer salidas» solo si alguna app tiene salida propia y Mezcla Stream en una sección plegada «Próximamente». Revisado con el backend simulado en temas claro y oscuro | Revisarla en la ventana real; decidir si se añade volumen por app o una mezcla Chat (estilo Wave Link) |
| 2026-11-16 | 6 | Stream Safe más limpia tras la revisión del dueño: textos explicativos movidos a los iconos ⓘ, «Todo en orden» y Notas en una línea compacta del encabezado (notas en un popover), menú ⋯ plano (estrella, «Reproducir en» y cables bajo su encabezado). Primitivos compartidos: el resaltado del menú se quita al salir con el ratón, el ⋯ ya no se queda visible tras cerrar el menú, la estrella y el ⋯ suben, bajan y rebotan con la tarjeta, y con barra de nivel el texto se centra en el espacio sobre ella (9,5 px arriba y abajo, medido). Revisado con el backend simulado en temas claro y oscuro; Effects sin cambios visuales | Revisar en la ventana real |
| 2026-11-18 | 6 | 6.4 cerrada en `feature/stream-safe-listen`: lectura de «Escuchar este dispositivo» (K688 y `CABLE Output`) con detalle del dispositivo y arreglo que abre la pestaña Grabación; modo transmisión manual a un clic desde la barra de título y la bandeja, sincronizado con el atajo. En `feature/titlebar-issues`, los pills «Stream Safe: OK» y «Running» se sustituyen por una sola alerta que aparece solo con problemas (motor, hallazgos de Stream Safe, carga del soundboard) y lleva a la pantalla donde se arreglan. Probado por el dueño en la app; caso «Escuchar» activo no probado | Prueba real con Discord (criterio de aceptación de la Fase 6); empezar la Fase 7 (7.1 volumen y mute por UAC) |
| 2026-11-18 | 7 | App generalizada a cualquier micrófono (K688 como perfil `MicProfile::FifineK688` por VID/PID), repo renombrado a `koda-fx-studio`. Fase 7 en tres sesiones paralelas: 7.1 nivel y mute de Windows (`crates/mic-device`), 7.3 mute sincronizado con opción de soundboard, 7.4 detalles del dispositivo y prueba de controles; pantalla Dispositivo compactada con secciones plegables. Verificado por el dueño con el K688 real. 7.2, 7.5 y 7.6 descartadas | Prueba real con Discord (criterios de las Fases 6 y 7); decidir entre Fase 8 (IA) y Fase 9 (pulido) |
| 2026-11-19 | 8 | Fase 8 en tres sesiones paralelas: 0.8 (bench y exportación RVC), 8.1 (ONNX Runtime + DirectML) y 8.2 (DeepFilterNet 3). RVC funciona rápido en la GPU, pero el dueño lo descartó por calidad; 8.1 y 8.3–8.5 descartadas y documentadas, solo se fusiona 8.2 | Ampliar efectos por categorías y catálogo de efectos a pantalla completa |
| 2026-11-19 | 5 | Corregido el desbordamiento horizontal de nombres largos en la tarjeta de reverb de convolución (`FxModuleCard` e `IrSlotPicker`): columnas `minmax(0, 1fr)`, `min-inline-size: 0`, elipsis y tooltip reactivo con `ResizeObserver`. Verificado en Chromium (1150×900 y 440×800) y `svelte-check` | Seguir ampliando efectos por categorías y catálogo de efectos |
| 2026-11-19 | 4 / 5 | Rediseño compacto de efectos y biblioteca IR ilimitada (`feature/effects-compact-redesign`): tarjetas compactas en `CardGrid` con switch propio y editor único acotado debajo (`ModulePanel`, compartido con Voz), sin tags `BYPASSED`/`MASTER OFF`, `Convolution reverb` sin `(Your IR)` ni `ADVANCED`, `ParamTarget::DynamicChoice` e índice v2 sin límite de 4 en Rust + `ItemPicker` expuesto en `/dev/primitives` y `/dev/audio`. Verificado con `cargo test --workspace` (1487), `clippy`, `svelte-check` y Chromium | Probar carga real de archivos IR en la ventana Tauri; seguir ampliando catálogo de efectos |
| 2026-11-19 | 3 / 4 / 9 | Pulido visual, transiciones y atajos globales completos en 4 worktrees en paralelo: aro interno alineado en `CardTile`, thumb centrado y burbuja acotada en `Slider` + `GainCard`, animación `expandSlide` al abrir/cerrar efectos y transición secuencial de pantallas en `AppShell`, atajos globales ampliados a toda la app en `Settings` (`ShortcutRow`, 6 secciones plegables con buscador, `docs/shortcuts.md`) y galerías `/dev/primitives` + `/dev/audio`. Verificado con `cargo fmt/clippy/test`, `svelte-check`, 69 tests JS y Chromium | Probar atajos globales reales en la ventana Tauri; seguir con la Fase 9 |
| 2026-11-19 | 3 / 4 / 9 | Contraste y relieve en primitivas `Kbd`, `TooltipLayer` y botón de borrar de `ShortcutRow` (`variant="solid" hue="ink"`), y borde de selección de `CardTile` desacoplado a `.card::after` con transición de opacidad para no desaparecer durante la animación de rebote al soltar. Verificado por el dueño en vivo y con `svelte-check` | Seguir con la Fase 9 y ampliar catálogo de efectos |
| 2026-11-20 | 8 (8.6, 8.7) | Catálogo de efectos en modal amplio (~92 % × 88 %) a dos columnas (`feature/effects-market`, `fix/effects-catalog-layout` y `refactor/catalog-card-tile`): `EffectsMarketModal` (título **Catálogo de efectos** / **Effects Catalog**, cabecera limpia sin maximizar ni contador), reutilización directa de `CardTile` y `CardGrid` compartidos con `FxModulesSection` (sin etiqueta `En uso`, usando el estilo rayado diagonal `muted` para efectos activos y estrella contrastada en favoritos), `ModulePanel` con subtítulo/pie, `Sheet`/`Modal` con `overscroll-behavior: contain` y botones `solid` `ink`, `Popover` con `restoreFocus`, buscador + filtros multiselección (`Categorías`, `Estado`, `Ordenar`), favoritos persistentes en `prefs` e inspector en vivo (`FxModuleControls`) con monitoreo y `Agregar`/`Quitar`. Ampliación del catálogo con 16 nuevos módulos DSP en tiempo real (25 efectos en total, `feature/effects-catalog-16`): Armonizador, Doblador/Chorus, Susurro, Distorsión (`Voz`), Audio 8D, Bajo el agua, Reverb mágica/Shimmer, Eco inverso (`Ambientes`), Cinta Vintage VHS/Vinilo, Mala señal/Packet Loss, Barrido Cyber Flanger/Phaser (`Retro & Radio`), Ventilador/Tremolo, Censura/Bleep con disparo al mantener y atajo global, Tartamudeo/Stutter, Mareado/Vibrato y Sinte 8-bit (`Fun`). Verificado con `cargo fmt/clippy`, `fs-voice-fx` (208 tests), `fs-core-service` (423 tests incl. `i18n_coverage`), `svelte-check` (0 errores/0 avisos) y 76 tests JS de `app/` | Crear presets de personajes usando los nuevos efectos y cerrar la Fase 8 |
| 2026-11-24 | 8 (8.6) | Correcciones del catálogo de efectos tras la auditoría (`fix/effects-catalog-ui`): en `FxModuleControls` las opciones van en filas propias sobre las perillas (rejilla regular, tres por fila en el inspector) y `ParamField` con `fit` pasa de control segmentado a `Select` cuando las etiquetas no caben (Distorsión en inglés, Sinte 8-bit en español); botón Bleep en fila propia. Reset desactivado del inspector atenuado sin rayado, cambio a una columna por container query del cuerpo del modal (< 960 px), foco inicial en el buscador, foco itinerante con flechas/Inicio/Fin en cada estante de `CardGrid` (`roving`, de 50 a 8 paradas de tabulación; la estrella sigue con Tab), `aria-current` en vez de `aria-pressed` para la tarjeta seleccionada y contador de resultados visible y con `aria-live` junto a Filtros, de ancho fijo. Verificado con el backend simulado a 1280×800 y 900×700 en inglés y español (25 efectos sin solapes ni desbordes en el inspector, tarjeta de la cadena revisada), `svelte-check` 0/0 y 76 tests JS | Revisar en la ventana real; valorar `roving` en presets, voces y soundboard |
| 2026-11-24 | 9 (9.6) | Instalador NSIS (`chore/nsis-installer`): `bundle.targets` solo `nsis`, `installMode: currentUser`, inglés + español con selector, WebView2 por bootstrapper silencioso, `header.bmp`/`sidebar.bmp` generados desde el icono (`installer/make_images.py`), hook de desinstalación para `%APPDATA%\KodaFX` y metadatos (editor, copyright, descripciones, categoría). Auditoría: CRT estática, modelo DeepFilterNet embebido, sin DLL ni `bundle.resources`. Compilado `Koda FX_0.1.0_x64-setup.exe` (14,5 MiB); instalación y desinstalación silenciosas (`/S`) probadas: la app arranca (en la bandeja, por `start_minimized`), accesos directos y entrada de registro creados y eliminados, datos del usuario conservados. `docs/installer.md` | Revisar a ojo el asistente con interfaz (selector de idioma, imágenes, casilla de borrar datos, que no se probó para no borrar los datos reales); 9.3 debe usar `Koda FX` como nombre del valor `Run` |
| 2026-11-24 | 9 (9.2) | Perfiles por app en `pull/app-profiles-d5d19e`: reglas proceso → preset (y voz opcional), «mientras está abierto» o «en primer plano», guardadas en las preferencias bajo una clave del backend (`app_profiles`); interruptor general apagado por defecto. Un hilo propio (fuera del hilo de audio) lee los procesos cada 1,5 s con ToolHelp y `GetForegroundWindow` (`fs-routing`) y la lógica pura (`core-service/app_profiles.rs`) decide: gana la primera regla de la lista; al salir el proceso se restaura el preset (y la voz, si se cambió) previo al primer cambio; un cambio manual mientras la regla está activa no se pelea ni se restaura hasta que el proceso salga y vuelva. UI en Ajustes → «Perfiles por app» (añadir, editar, borrar, prioridad, apps abiertas) e indicador en la barra de título. Verificado con pruebas unitarias de coincidencia, prioridad y restauración, `clippy`, `svelte-check` | Probar con un juego real; valorar guardar las ediciones sin guardar del preset previo antes de cambiar (hoy se restaura el preset tal como está guardado) |
| 2026-11-24 | 9 (9.3) | Inicio con Windows y retomar el último estado (`pull/autostart-bc7d4b`): `tauri-plugin-autostart` con entrada `Run` del usuario y argumento `--autostart` (arranca oculto en la bandeja; un segundo arranque con ese argumento no muestra la ventana); ajuste `launch_at_login` (apagado por defecto) como fuente de verdad, reaplicado al abrir. Ya se guardaban dispositivos, preset, personaje, FX maestro, ganancias, comportamiento, bandeja y cierre a bandeja; el mute, el monitoreo y el modo transmisión siguen sin guardarse a propósito. Nuevo `last_session` en `settings.json`: geometría de la ventana (posición, tamaño y maximizado, descartada si queda fuera de los monitores) y estado del motor según la última acción del usuario (salir no cuenta como detenerlo), con la opción «Recordar si el motor estaba apagado». Verificado con pruebas de `fs-core-service`, `clippy` y `svelte-check` | Comprobar un reinicio real de Windows con «Iniciar con Windows» activo |
| 2026-11-24 | 9 (9.4) | Robustez (`feature/robustness-logging`): `tracing` en core-service, routing, mic-device y la capa Tauri (sin `eprintln!`), registros diarios en `%LOCALAPPDATA%\KodaFX\logs` (7 archivos, escritura síncrona para que un pánico llegue al disco antes del `abort`), nivel por `KODA_FX_LOG` (sintaxis `EnvFilter`, por defecto `info`). Gancho de pánico con hilo, ubicación y backtrace. El supervisor del motor ya reconectaba solo ante `AUDCLNT_E_DEVICE_INVALIDATED`; encima, `AudioService::supervise_engine` reconstruye el motor si su supervisor muere o queda `Failed` (procesador perdido), con backoff 1 s → 30 s que se reinicia tras 60 s estable, y lo muestra en la alerta de la barra de título (`engine_recovering`). Los glitches del hilo de audio (underruns, discontinuidades) se leen de los contadores atómicos desde el hilo de control y se registran como mucho cada 30 s. Ajustes › Acerca de: «Abrir carpeta de registros» y «Copiar informe de diagnóstico» (versión, compilación de Windows, nombres de dispositivos, estado del motor, últimos 50 avisos y errores con la carpeta de usuario enmascarada; no se envía nada). Verificado con pruebas unitarias (backoff, informe, enmascarado, capa de errores recientes, archivo rotativo), `clippy`, `svelte-check` y 13 tests JS de la alerta. La prueba real de fallo (`engine_failure_live`, ignorada) no se pudo ejecutar: `CABLE Input` estaba en uso exclusivo por otra instancia | Ejecutar `cargo test -p fs-audio-engine --test engine_failure_live -- --ignored` con la app cerrada; desconectar el micrófono en la ventana real y revisar el registro |
| 2026-11-24 | 9 (9.6b) | Koda FX Setup (`feature/branded-setup`): crate `tools/setup` (Tauri 2) con el NSIS embebido y manejado en silencio, UI en `app/src/setup` reutilizando `$lib/ui` e i18n (`setup.*` en en/es), `scripts/build-setup.ps1` → `Koda FX Setup 0.1.0.exe` (19,26 MiB; el NSIS de 14,85 MiB queda como artefacto). En la app: `--quit` por la instancia única y `setup-handoff.json` para «Iniciar con Windows» (solo el «sí»). Verificado de verdad con la prueba ignorada `real_install_cycle` contra el NSIS real: instalación nueva sin acceso del escritorio, app lanzada y cerrada con `--quit`, rechazo con la app abierta, reparación, desinstalación conservando `%APPDATA%\KodaFX` y cancelación con vuelta atrás; `--classic` lanza el NSIS clásico y limpia `%TEMP%`. Pantallas revisadas con el backend simulado en el navegador (en/es); la ventana real no se pudo manejar con clics (acceso denegado). `clippy`, 12 tests y `svelte-check` sin errores | Recorrer a mano la ventana real del setup (instalar, abrir, reparar, desinstalar, cerrar durante la instalación) y la ruta sin WebView2 en una máquina limpia; probar una actualización real con una versión 0.1.1 |
| 2026-11-24 | 9 (9.1) | Primer uso (`pull/first-run-489e8a`). Nuevo crate `fs-system-setup`: detecta el controlador de VB-Cable (clave `VB:VBCABLE` de desinstalación), busca `VBCABLE_Driver_Pack*.zip` en Descargas (o el archivo/carpeta que elija el usuario), lo extrae con el `tar.exe` de Windows a una carpeta temporal nueva, comprueba la firma de VB-Audio (`Get-AuthenticodeSignature`) y lanza `VBCABLE_Setup_x64.exe` elevado (UAC; el rechazo se distingue) y reinicia Windows bajo confirmación; nunca descarga ni redistribuye el controlador. `core-service/first_run.rs`: progreso bajo la clave `first_run` de las preferencias (propiedad del backend), lógica pura de evaluación de dispositivos y fases de VB-Cable (presente, falta, instalador en curso, reinicio pendiente con hora de arranque para saber si ya se reinició, omitido) y del resultado de la instalación. UI en `app/src/lib/setup`: asistente (revisión → configuración rápida → recorrido), se omite solo si todo está presente, no aparece con la ventana oculta (`--autostart`), «Más tarde» con recordatorio en la barra de título, avisos de reinicio pendiente (con «Reiniciar ahora») y de VB-Cable omitido (descartable); recorrido con foco en elementos reales (`data-tour`), teclado (flechas, Inicio/Fin, Esc), movimiento reducido y ventanas pequeñas. Mock con escenarios (`?setup=cable_missing|reboot_pending|reboot_stale|no_mic|no_output|ready|done`, `__fsMock.setupInstall(...)`, `__fsMock.plugMic(...)`). Verificado: pruebas Rust (estado, evaluación, paquete, extracción real de zip, detección real del controlador y de la firma en este equipo, `probe_components` real: cable listo, K688, 2 micrófonos, 3 salidas), 33 tests JS, `clippy`, `svelte-check` y cada rama del asistente en el navegador con el mock | Probar en la app real el flujo de instalación completo en un equipo sin VB-Cable (aquí está instalado; no se desinstaló ni se reinició); sin VB-Cable el motor no arranca (necesita una salida de voz), así que «omitir» solo deja explorar la app salvo que se elija otra salida en Dispositivo: valorar un modo solo monitoreo |
| 2026-11-24 | 9 | Pulido de la UI (`pull/app-ui-polish-e4df66`): en Inicio, Guardar / Revertir / Guardar como nuevo se alinean a la derecha junto al botón «…», ahora `IconButton` soft neutral de la misma altura (32 px), sin mover el título ni el chip; tarjetas de tema con pistas fijas de 176 px que pasan a otra fila (y `minmax(0, 1fr)` en la rejilla de Ajustes, que ensanchaba la página); Acerca de usa un `AboutCard` común (mismo panel, título `display-lg`, pista y botones sólidos) para las tarjetas Koda FX, Configuración y recorrido, Diagnóstico y galerías. Verificado con `svelte-check` 0/0 y el backend simulado a 1280×800, 900×700 y 1440×800 | Revisar en la ventana real |
| 2026-11-24 | 9 (9.6b) | Pulido de Koda FX Setup (`pull/setup-polish-d844ed`): la capa de profundidad del icono se inclina junto con la cara; ventana transparente y sin sombra DWM con marco redondeado y recortado en la UI (sin esquinas cuadradas); selector EN/ES compacto (26 px) alineado con minimizar/cerrar; al terminar el instalador, los pasos pendientes se marcan como hechos uno a uno y un resumen continúa con un botón o solo tras una cuenta atrás de 5 s que se detiene con cualquier interacción (también en la desinstalación); escenario `?mock=fast`. Verificado con `svelte-check`, `clippy -p koda-fx-setup` y el mock en el navegador (en, normal y rápido) | Comprobar en la ventana real que la transparencia recorta bien las esquinas en Windows 11 y que la falta de sombra se ve bien; recompilar con `scripts/build-setup.ps1 -SkipApp` |
