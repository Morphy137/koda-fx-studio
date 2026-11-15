# Fase 4 — Vocoder y auto-tune

> Estado: implementado y probado con señales sintéticas. **Nadie lo ha escuchado con una voz real**: la calidad subjetiva, la inteligibilidad y los valores por defecto son hipótesis sin validar.

Ambos procesadores viven en `crates/voice-fx` (DSP puro, sin E/S, sin dependencias nuevas) y siguen el contrato de tiempo real: sin asignaciones, bloqueos ni pánicos en `process`/`reset`; parámetros atómicos suavizados.

## Vocoder (`fs_voice_fx::effects::{Vocoder, VocoderParams}`)

**Diseño.** Vocoder de canales con portadora interna y latencia cero.

- Análisis: banco de pasa-banda (biquad, `fs_dsp::biquad::band_pass`) espaciado logarítmicamente de 100 Hz a 8 kHz (límite 0,45·fs), con Q elegido para que las bandas vecinas se crucen a −3 dB. Cada banda tiene un seguidor de envolvente sobre `|x|` (ataque fijo 2 ms, release configurable).
- Síntesis: la portadora pasa por un banco idéntico; cada banda se multiplica por la envolvente de voz y se suman.
- Portadora: diente de sierra con polyBLEP mezclado con ruido blanco con una mezcla que conserva la potencia (`cos`/`sin`). El ruido mantiene las consonantes inteligibles.
- Estéreo: una sola portadora y un solo banco de síntesis; el análisis y las envolventes son por canal.
- Cambiar `bands` en caliente: el número de bandas se suaviza como valor continuo (50 ms); la banda `i` tiene ganancia `clamp(bands − i, 0, 1)` y las frecuencias centrales se reajustan cada 1 ms mientras dura la transición. Todo el estado es de tamaño fijo para 32 bandas: no hay asignaciones.
- `mix = 0` (sin rampa) deja el búfer intacto (bypass exacto) y reinicia el estado.
- Entrada saneada (NaN/inf a 0, límite ±16); la salida también.

| Parámetro (campo de `VocoderParams`) | Tipo | Rango | Defecto |
|---|---|---|---|
| `bands` | `FloatParam` (se redondea a entero) | 16 a 32 | 24 |
| `carrier_hz` | `FloatParam` | 50 a 500 Hz | 110 |
| `noise` | `FloatParam` | 0 a 1 | 0,2 |
| `release_ms` | `FloatParam` | 5 a 200 ms | 30 |
| `mix` | `FloatParam` | 0 a 1 | 1 |

Constantes públicas con esos límites en `effects::vocoder` (`BANDS_MIN`, `CARRIER_MAX_HZ`, etc.).

**Latencia:** 0 fotogramas.

**Nivel (medido, vocal sintética de 137 Hz, 48 kHz):** RMS salida/entrada = 0,95 (16 bandas), 0,99 (24), 0,95 (32) con `noise = 0,2`; 1,03 con `noise = 0`; 0,64 con `noise = 1` (ruido puro, sin armónicos que alineen con las bandas). La ganancia (`LEVEL_BASE_GAIN = 3,3`, escalada por `sqrt(bands/24)`) se calibró con esa señal; con voz real puede variar unos dB.

**Límites conocidos:** con portadora grave y bandas estrechas (100 Hz) una banda puede no contener ningún armónico y quedar muda; el ruido lo mitiga. Las bandas bajas tienen rizado por la rectificación (a 100 Hz, release corto). Cambiar `bands` desliza las frecuencias de los filtros y puede sonar como un barrido breve.

## Auto-tune (`fs_voice_fx::pitch::{AutoTune, AutoTuneParams}`)

**Diseño.** Reutiliza `PitchDetector` (YIN) y `Psola` sin modificarlos; `PitchFormantShifter` no cambia.

1. El detector estima f0 (en estéreo, sobre la señal media).
2. f0 se convierte a nota MIDI continua y se busca la nota permitida más cercana de la tonalidad/escala.
3. Histéresis: la nota objetivo solo cambia si la nueva gana por más de 0,25 semitonos; se olvida tras 150 ms sin voz o al cambiar tonalidad/escala.
4. Desviación = `(nota − pitch) · amount`, limitada a ±6 semitonos, suavizada con un polo con constante `speed_ms` (mínimo interno 2 ms) y convertida en razón de PSOLA.
5. Sin voz o silencio: la corrección se mantiene 50 ms y luego vuelve a razón exactamente 1, momento en que PSOLA usa su ruta neutra con la misma latencia. No hay mezcla seco/húmedo.
6. Estéreo: una sola instancia de PSOLA con tiempos de grano compartidos.

| Parámetro (campo de `AutoTuneParams`) | Tipo | Rango | Defecto |
|---|---|---|---|
| `key` | `FloatParam` (entero; C = 0) | 0 a 11 | 0 |
| `scale` | `FloatParam` (entero) | 0 cromática, 1 mayor, 2 menor natural, 3 pentatónica mayor, 4 pentatónica menor | 1 |
| `speed_ms` | `FloatParam` | 0 a 400 ms (0 = ajuste duro) | 30 |
| `amount` | `FloatParam` | 0 a 1 | 1 |

Constantes `SCALE_*` en `pitch::autotune`.

**Latencia:** 1920 fotogramas a 48 kHz (40 ms), la de PSOLA; `latency_frames()` la informa y un test de impulso comprueba que coincide exactamente.

**Precisión (medida):** con tonos armónicos estacionarios sintéticos 30 cents por encima o por debajo de una nota, la salida cae a menos de 0,2 cents de la nota (resolución de medida ≈ 0,35 cents; método: barrido espectral con ventana Hann, no cruces por cero). Un tono ya afinado se mantiene (< 3 cents); `amount = 0` entrega la entrada retrasada bit a bit. Cromática y Do mayor eligen Do# y Re para un tono 20 cents sobre Do#.

**Límites conocidos:** las pruebas usan tonos estacionarios y un glissando; no se midió vibrato, voz con ruido ni voces reales. La precisión depende del detector (60 a 500 Hz). Con `speed_ms` bajo y voz inestable la razón puede oscilar entre actualizaciones del detector (cada 10 ms). Los ataques y consonantes pasan por PSOLA con periodo retenido o de 160 Hz mientras haya corrección activa.

## Coste de CPU (compilación release, bloques de 480 fotogramas = 10 ms)

| Procesador | Mono, media | Estéreo, media | Máximo observado |
|---|---|---|---|
| Vocoder 16 bandas | 46 µs (0,46 %) | 72 µs (0,72 %) | 346 µs |
| Vocoder 24 bandas | 66 µs (0,66 %) | 105 µs (1,05 %) | 366 µs |
| Vocoder 32 bandas | 82 µs (0,82 %) | 139 µs (1,39 %) | 433 µs |
| Auto-tune (varios ajustes) | 53 a 57 µs (0,5 a 0,6 %) | 66 a 81 µs (0,7 a 0,8 %) | 478 µs |

Medido con `cargo test --release -p fs-voice-fx --test vocoder_autotune_alloc -- --ignored --nocapture`; los máximos incluyen ruido del sistema operativo.

## Verificación

Pruebas en `crates/voice-fx/tests/`: `vocoder_behavior.rs`, `autotune_behavior.rs`, `vocoder_autotune_alloc.rs` (asignaciones en mono y estéreo con cambios de parámetros y `reset`) y pruebas unitarias en cada módulo.

## Pendiente

- Escuchar ambos efectos con una voz real y ajustar defaults (portadora, `noise`, `speed_ms`).
- Registrar los parámetros en la aplicación (tarea del otro agente).
