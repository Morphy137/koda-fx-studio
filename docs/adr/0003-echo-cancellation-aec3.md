# ADR 0003 — Cancelación de eco acústico: AEC3 de WebRTC con `sonora`

- **Estado:** Aceptada (2026-11-25)

## Contexto
Koda FX no cancelaba el eco y la propia guía (paso "Apps" del primer arranque, README) pedía
apagar la cancelación de eco de Discord. En una llamada real, un amigo con el preset Gaming y
parlantes devolvía la voz de los demás por su micrófono; con el AEC de Discord encendido no pasaba.
La app tiene que cancelar el eco ella misma, porque sus efectos (puerta, compresor, cambio de voz)
deforman el eco antes de que Discord lo vea y el AEC de Discord ya no puede quitarlo bien.

Un AEC necesita dos señales: el micrófono y la **referencia** (lo que suena por los parlantes o
audífonos). La referencia es la salida del PC **sin el propio Koda FX**: si incluyera el monitoreo
o el soundboard, el AEC borraría la voz del usuario.

## Opciones evaluadas
| Opción | Calidad | Integración | Veredicto |
|---|---|---|---|
| [`sonora`](https://crates.io/crates/sonora) 0.3 (port puro en Rust del APM de WebRTC: AEC3, BSD-3) | AEC3 completo: estimación de retardo, filtro adaptativo particionado en frecuencia, supresor de eco residual, ruido de confort, detección de deriva | Rust puro, sin toolchain C/C++; mismo `rustc` que el resto | **Elegida** |
| `aec3` 0.4 / `aec3_rs` 0.1 (otros ports de AEC3) | Parecida en teoría | Menos maduros (0.1 sin repositorio; 0.4 con menos cobertura de pruebas) | Descartadas |
| `webrtc-audio-processing` (bindings al C++ original) | Referencia | Compila WebRTC con meson/ninja y un compilador C++; frágil en Windows y fuera de los scripts de build actuales | Descartada |
| SpeexDSP (`speexdsp` bindings, C) | Peor que AEC3 (MDF + supresor simple, sin estimación robusta de retardo) | Toolchain C | Descartada |
| Implementación propia (PBFDAF/NLMS + supresor) en `crates/dsp` | Llegar a la calidad de AEC3 (retardo, doble conversación, ruido de confort) es mucho trabajo | Pura | Descartada frente a un port probado |

`sonora` lo mantiene dignifiedquire (n0/iroh), está validado contra el C++ de referencia y no
arrastra dependencias con licencias problemáticas (todas BSD-3 / MIT / Apache / Zlib).

## Decisión
- Nuevo crate **`crates/echo-cancel` (`fs-echo-cancel`)**, DSP puro: el procesador
  `EchoCanceller` envuelve `sonora::AudioProcessing` con solo AEC3 (y su filtro paso alto de
  80 Hz), en tramas de 10 ms, y un alineador que lee la referencia del anillo SPSC con un lazo PI
  y remuestreo fraccional (la misma técnica que el compensador de deriva del motor). Se separa
  de `fs-dsp` igual que `fs-denoise-hq`: dependencia pesada en su propio crate.
- **Referencia:** loopback **por proceso** en modo `PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE`
  sobre el PID de Koda FX (medido en la Fase 0: captura todo lo que suena en el PC salvo la app,
  sea cual sea el dispositivo de salida, así que "sigue" al dispositivo predeterminado sin hacer
  nada). Un hilo de `fs-audio-engine` la captura a 48 kHz y la empuja en mono al anillo.
- **Posición:** primer módulo de la cadena, antes de la ganancia de entrada, fijo (no reordenable):
  el filtro adaptativo modela un camino de eco lineal y cualquier proceso no lineal o variable
  antes de él (puerta, denoise, compresor, cambios de ganancia) lo rompe.
- **Fuerza** (baja / normal / alta) cambia solo el supresor residual (umbrales de enmascaramiento
  ENR y la ganancia del eco estimado). Un cambio construye una instancia nueva en el hilo de
  control y la pasa al hilo de audio por una cola SPSC; la vieja vuelve por otra cola.

## Consecuencias
- **Latencia:** AEC3 añade ~9 ms (432 muestras: banco de filtros de 3 bandas de WebRTC y su
  entramado de 64 muestras). La respuesta no es un retardo puro sino un filtro corto dispersivo.
  La referencia pasa por un anillo de 20 ms; el eco tiene que llegar al micrófono después que su
  referencia al AEC, lo que se cumple con la latencia de reproducción habitual en modo compartido.
- **Tiempo real:** `process` no asigna ni libera memoria (probado con un asignador contador). El
  generador de ruido de confort de AEC3 libera un vector a los 4 s de vida; por eso cada instancia
  se "calienta" 4,2 s con ruido de −70 dBFS en el hilo de control (32 ms de CPU). Coste en uso:
  ~80 µs por trama de 10 ms.
- **Medido en pruebas sintéticas** (`crates/echo-cancel/tests/echo.rs`): ERLE ≈ 41 dB en
  conversación simple, ≈ 42 dB con 100 ppm de deriva de reloj; en doble conversación la voz cercana
  se mantiene a −0,9 dB con el eco 7 dB por debajo, y baja entre 5 y 9 dB (según la fuerza) si el
  eco es 5 dB más fuerte que la voz.
- Si el loopback no se puede abrir, AEC3 sigue corriendo con referencia en silencio (no quita
  nada, la voz no salta en el tiempo) y la UI muestra "sin referencia".
- No cancela el eco de lo que suena **fuera** del PC (otro dispositivo, una tele), ni lo que la
  propia app reproduce (es intencional).
