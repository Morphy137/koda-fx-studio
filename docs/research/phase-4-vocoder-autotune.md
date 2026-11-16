# Fase 4 — Vocoder y auto-tune

> Estado: implementado y probado con señales sintéticas. **Nadie lo ha escuchado con una voz real**: la calidad subjetiva, la inteligibilidad y los valores por defecto son hipótesis sin validar.

Ambos procesadores viven en `crates/voice-fx` (DSP puro, sin E/S, sin dependencias nuevas) y siguen el contrato de tiempo real: sin asignaciones, bloqueos ni pánicos en `process`/`reset`; parámetros atómicos suavizados.

## Vocoder (`fs_voice_fx::effects::{Vocoder, VocoderParams}`)

**Diseño.** Vocoder de canales con portadora interna y latencia cero.

- Análisis: banco de pasa-banda de cuarto orden (dos secciones biquad `band_pass` en cascada) espaciado logarítmicamente de 100 Hz a 8 kHz (límite 0,45·fs), con Q elegido para que las bandas vecinas se crucen a −3 dB. Cada banda sigue la **potencia** (x²) con ataque de 8 ms y release `release_ms` (en amplitud) y usa su raíz.
- Síntesis: la portadora pasa por un banco idéntico; cada banda se escala a potencia unidad (según su ancho de banda equivalente de ruido), con polaridad alterna entre bandas vecinas, se multiplica por la envolvente de voz y se suman.
- Portadora: tren de pulsos limitado en banda (diferencia de un diente de sierra polyBLEP) mezclado con ruido blanco con una mezcla que conserva la potencia (`cos`/`sin`); ambos tienen espectro plano. Cuando más del 35–60 % de la energía de voz está por encima de 2 kHz (fricativas), la portadora pasa a ruido.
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

**Nivel (medido, vocal sintética de 137 Hz, 48 kHz):** RMS salida/entrada = 1,04 (16 bandas), 1,02 (24), 0,95 (32) con `noise = 0,2`; 1,01 con `noise = 0`; 1,03 con `noise = 1`. La ganancia (`LEVEL_BASE_GAIN = 0,7`) ya no depende del número de bandas; con voz real puede variar unos dB.

### Inteligibilidad (`vocoder_intelligibility.rs`)

**Causa medida.** Con ruido blanco o un tren de pulsos plano a la entrada, el
vocoder original devolvía una pendiente de 18 dB: +10 dB a 200 Hz y −8 dB a
8 kHz. El diente de sierra pierde potencia por banda al subir (1/f), así que
F2, F3 y las consonantes salían apagadas. Al corregir la portadora aparecieron
otros tres errores que la pendiente ocultaba: el seguidor de pico (ataque de
2 ms) leía las ráfagas por periodo de la voz en bandas anchas como picos (+11 dB
arriba con entrada armónica); los filtros de segundo orden dejaban que los
formantes se filtraran a bandas lejanas; y, con dos secciones, bandas vecinas
quedan a unos 180° en el cruce, de modo que su suma coherente se cancelaba
(−10 dB entre centros) hasta alternar la polaridad.

**Medida.** Una frase sintética (vocales con formantes en movimiento, tres
fricativas de 4–10, 2–6 y 1,2–9 kHz y huecos) se compara en bandas de un
tercio de octava (mínimo 300 Hz, 200 Hz–9,5 kHz): correlación temporal de las
envolventes de amplitud por banda (como STOI), distancia de la forma espectral
por trama y conservación de la energía alta de las fricativas. Un pasa-bajos de
1 kHz de control da 6,6 dB de distancia y −37 dB de energía alta.

| Medida (`synth`) | Antes (24 bandas, 130 Hz, ruido 0,1, release 25) | Después (32, 130 Hz, ruido 0, release 15) |
|---|---:|---:|
| Correlación de envolventes | 0,84 | 0,91 |
| Distancia de forma espectral | 4,51 dB | 2,49 dB |
| Cuota de energía > 3 kHz en fricativas | −4,53 dB | −0,06 dB |
| Nivel de las fricativas | −4,05 dB | −0,91 dB |
| Peor banda (1,4–5,6 kHz) | −8 dB | −1 dB |
| Respuesta estática hasta 8,9 kHz | ±9 dB | ±2 dB |
| Periodicidad de portadora en fricativas | 0,69–0,86 (zumbido) | 0,01–0,09 (siseo) |
| Periodicidad en vocales | — | 0,92–0,95 (sigue robótica) |

La banda por encima de 8,9 kHz queda −8 a −11 dB: está fuera del rango del
vocoder (centros hasta 8 kHz). **Sin verificar de oído**: la frase es sintética
y la prueba es un indicador, no una escucha; con voz real una /i/ muy brillante
podría acercarse al umbral de fricativa.

**Límites conocidos:** con portadora grave y bandas estrechas (100 Hz) una banda puede no contener ningún armónico y quedar muda. Las bandas bajas tienen rizado por la rectificación (a 100 Hz, release corto). Cambiar `bands` desliza las frecuencias de los filtros y puede sonar como un barrido breve.

## Personaje `ghost`

El fantasma anterior era sobre todo un eco: un delay ping-pong de 220 ms con
realimentación 0,48 dentro de una reverberación. Ahora es un susurro que
tiembla dentro de un espacio enorme, con los efectos existentes:

| Antes | Después |
|---|---|
| pitch −1,5, formantes +2,5 | pitch 0, formantes +3 (más fino, sin cuerpo) |
| delay 220 ms, realimentación 0,48, mezcla 0,28 | sin delay |
| — | vocoder con portadora de ruido puro, mezcla 0,5 (capa de susurro) |
| — | modulador en anillo a 10 Hz (mínimo del control), mezcla 0,2 (temblor) |
| reverb 0,92 / 3,0 s / amortiguación 0,45 / pre-delay 55 ms / mezcla 0,55 | reverb 0,95 / 5,0 s / 0,3 (más aire) / pre-delay 90 ms / mezcla 0,45 |

Medido con `ghost_character.rs` (cadena reconstruida en el orden de la
aplicación): un clic deja un eco discreto que sobresale 29,0 dB de su entorno
antes y 2,8 dB después (cola difusa); la periodicidad de una vocal sostenida
baja de 0,99 a 0,44 (voz aireada, susurrada); la variación de la envolvente
en tramas de 10 ms sube de 3,7 a 7,7 dB por el temblor. Que suene "a fantasma"
no se puede medir: **sin verificar de oído**.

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

**Límites conocidos:** las pruebas usan tonos estacionarios y un glissando; no se midió vibrato, voz con ruido ni voces reales. La precisión depende del detector (60 a 500 Hz). Con `speed_ms` bajo y voz inestable la razón puede oscilar entre actualizaciones del detector (cada 10 ms). Las consonantes sordas pasan por la ruta de ruido de PSOLA (sin cambio de tono, ver `phase-4-pitch.md`).

### Tonalidad y escala ("no hacen nada")

Se comprobó de extremo a extremo. `autotune_key_and_scale_choices_change_the_tuned_note`
(en `crates/core-service/src/modules.rs`) escribe `fx_autotune.key` y
`fx_autotune.scale` como textos a través de los mismos cierres de elección que
usa el servicio, lee el valor de vuelta del DSP y pasa un tono 40 cents por
encima de Do#4 por el propio procesador ensamblado: cromática → Do#, Do mayor →
Re, Re mayor → Do#, Do pentatónica menor → Do y La pentatónica menor → Re
(error < 10 cents). **El cableado funciona; no había fallo.**

En el DSP (`spoken_glide_becomes_a_staircase_on_the_chosen_key_and_scale`), un
deslizamiento hablado de 180 a 260 Hz sin notas sostenidas:

| Ajuste | Tramas sobre la escala (±20 cents) | Cambios de nota |
|---|---:|---:|
| Entrada (medida sobre Do mayor) | 20 % | 6 |
| Do mayor, velocidad 0 | 92 % | 7 |
| Fa# mayor, velocidad 0 (sobre su escala / sobre Do mayor) | 95 % / 20 % | 5 |
| Do pentatónica mayor, velocidad 0 | 97 % | 4 |
| Do mayor, velocidad 150 ms | 23 % | 6 |
| Do mayor, cantidad 0,5 | 41 % | 6 |

Conclusión honesta: funciona, pero en el habla cambiar de tonalidad desplaza
cada escalón como mucho un semitono, y con escala mayor los escalones son de
uno o dos semitonos: casi inaudible. La voz `tuned` pasa de Do mayor a **Do
pentatónica mayor** (escalones más anchos, menos y más evidentes; velocidad 0,
cantidad 1) y su descripción dice ahora que está pensada para cantar. **Sin
verificar de oído.**

## Coste de CPU (compilación release, bloques de 480 fotogramas = 10 ms)

| Procesador | Mono, media | Estéreo, media | Máximo observado |
|---|---|---|---|
| Vocoder 16 bandas | 88 µs (0,88 %) | 142 µs (1,42 %) | 245 µs |
| Vocoder 24 bandas | 130 µs (1,30 %) | 203 µs (2,03 %) | 332 µs |
| Vocoder 32 bandas | 166 µs (1,66 %) | 266 µs (2,66 %) | 491 µs |
| Auto-tune (varios ajustes) | 53 a 57 µs (0,5 a 0,6 %) | 66 a 81 µs (0,7 a 0,8 %) | 478 µs |

Medido con `cargo test --release -p fs-voice-fx --test vocoder_autotune_alloc -- --ignored --nocapture`; los máximos incluyen ruido del sistema operativo. El vocoder cuesta el doble que antes por los filtros de cuarto orden; la máquina estaba además cargada por otra compilación, así que las cifras son pesimistas.

## Verificación

Pruebas en `crates/voice-fx/tests/`: `vocoder_behavior.rs`, `autotune_behavior.rs`, `vocoder_autotune_alloc.rs` (asignaciones en mono y estéreo con cambios de parámetros y `reset`) y pruebas unitarias en cada módulo.

## Pendiente

- Escuchar ambos efectos con una voz real y ajustar defaults (portadora, `noise`, `speed_ms`).
- Registrar los parámetros en la aplicación (tarea del otro agente).
