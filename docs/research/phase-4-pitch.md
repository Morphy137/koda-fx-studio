# Fase 4 — mediciones de pitch y formantes

## Estado y alcance

Prototipo en Rust puro, sin dependencias nuevas: detector YIN decimado,
TD-PSOLA y remuestreo de granos con filtro de 32 coeficientes para formantes.
Pitch y formantes usan controles atómicos independientes, con rampas. En
estéreo cada canal tiene su propia detección; si ambas frecuencias coinciden,
comparten la posición de granos, con transición suave. Si no coinciden se
procesan por separado. Los segmentos considerados no
sonoros pasan por la señal directa retardada, con fundido en las transiciones.
Una corrección por grano evita la continua que el primer prototipo generaba;
una compensación de nivel suavizada limita la ganancia a 8×.
Los datos de esta nota son **pruebas sintéticas**, no una evaluación auditiva.

## Latencia

A 48 kHz, `latency_frames()` declara **1.920 muestras (40 ms)**. Con ambos
controles a cero, un impulso sale exactamente 1.920 muestras después y el
error absoluto máximo de un tono armónico retardado fue **0,0** en la prueba.
El detector necesita 1.608 muestras (33,5 ms) antes de su primera estimación;
su ventana se solapa con el retardo del procesador y no se suma por separado.

En el camino sonoro activo, PSOLA mueve y repite fragmentos: una latencia fija
no describe la posición de todos los eventos. La sonda diferencial
`pitch_latency.rs` añadió un impulso de 0,05 a un tono de 160 Hz y comparó dos
instancias. Con −12 semitonos, la primera diferencia apareció a 1.622 muestras
y la mayor a 1.993 (33,79 y 41,52 ms). Con +5, aparecieron a 1.592 y 1.891
(33,17 y 39,40 ms). Son resultados de esa señal, no cotas generales; por tanto
**40 ms es la alineación nominal, no una garantía de que cada transitorio
activo llegue en 40 ms o menos**. La ruta de la aplicación y VB-Cable agregan
su propia latencia, no medida aquí.

## Coste en CPU

Compilación `release`, 48 kHz, mono, 1.000 bloques de 480 muestras por caso.
Solo se temporizó `process`, no la generación del tono ni `prepare`. La tabla
presenta el promedio como porcentaje de 10 ms y el máximo observado, que **no**
es una garantía de peor caso. Comando:

`cargo test --release -p fs-voice-fx --test pitch_realtime_alloc processing_cost_on_harmonic_signal -- --ignored --nocapture`

| Entrada | Pitch | Formantes | Promedio | % de 10 ms | Máximo observado |
|---|---:|---:|---:|---:|---:|
| 160 Hz | −12 | 0 | 51,454 µs | 0,515 % | 94,800 µs |
| 160 Hz | 0 | 0 | 36,656 µs | 0,367 % | 153,900 µs |
| 160 Hz | +12 | 0 | 63,250 µs | 0,633 % | 128,600 µs |
| 160 Hz | 0 | −12 | 104,213 µs | 1,042 % | 187,200 µs |
| 160 Hz | 0 | +12 | 104,463 µs | 1,045 % | 211,900 µs |
| 160 Hz | −12 | +12 | 105,160 µs | 1,052 % | 183,900 µs |
| 160 Hz | +12 | +12 | 174,507 µs | 1,745 % | 392,400 µs |
| 60 Hz | −12 | +12 | 103,389 µs | 1,034 % | 348,300 µs |
| 500 Hz | +12 | +12 | 166,967 µs | 1,670 % | 254,000 µs |

No se midió la carga completa de la aplicación ni el peor caso en estéreo o con
un juego abierto. La prueba de asignaciones y liberaciones pasó en mono y
estéreo, incluyendo cambios de parámetros y `reset`; no detectó actividad de
heap en esas rutas. No demuestra por sí sola ausencia de todos los fallos de
tiempo real.

## Precisión y artefactos observados

- Tonos armónicos de 60, 100, 160, 240 y 500 Hz: para −12, −5, 0, +5 y +12
  semitonos, las ventanas analizadas quedaron dentro del **1,5 %** de la
  frecuencia esperada. El estimador de prueba se contrastó también con señales
  de segundo armónico dominante y fundamental ausente; no cuenta únicamente
  cruces por cero.
- En una vocal sintética de 120 Hz, las 25 combinaciones de pitch y formantes
  en −12, −5/−6, 0, +5/+6 y +12 conservaron la frecuencia y desplazaron el
  pico de envolvente dentro de la tolerancia de la prueba, que tiene en cuenta
  la separación entre armónicos. También se probó una señal de 60 Hz con pitch
  −12 y formantes +12, sin huecos largos en la ventana analizada.
- En un tono armónico de 160 Hz, el RMS fue 0,331210 a cero, 0,331072 a −2 y
  0,331471 a +2 semitonos con la compensación activada. En una senoide de
  120 Hz, formantes −12 conservó el 89,7 % del RMS neutral; el tope de ganancia
  impide garantizar nivel constante para cualquier entrada. La compensación
  puede alterar transitorios y debe evaluarse con voz real.
- En una senoide de 120 Hz, el diagnóstico de `pitch_gain.rs` estimó la potencia
  fuera de la componente sinusoidal de F0 solicitada: 52,5 % a −2, 28,6 % a +2,
  83,3 % a −12 y 0,055 % a +12 semitonos. Incluye armónicos esperables de PSOLA,
  modulación y errores de la estimación: **no mide por sí solo artefactos
  audibles**. Ya hay diferencias espectrales a ±2; no se ha determinado dónde
  empiezan los artefactos perceptibles.
- La primera versión identificó erróneamente como voces tonos de 620 Hz y
  11.900 Hz. Ahora se rechazan esos dos casos con búsqueda fuera del rango y
  una comparación de energía antes y después de la decimación. Esta protección
  no equivale a un filtro antialias completo: otros casos, ruido y voz real
  requieren validación.

## Verificación y recomendación

Pasaron `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --
-D warnings` y `cargo test --workspace`. Las sondas de tiempo y métricas son
pruebas `ignored` por defecto y se ejecutaron explícitamente en `release`.

El prototipo es apto para continuar experimentos, **no está validado para uso
diario**. Nadie lo ha escuchado con una voz real ni con el K688; faltan prueba
auditiva, transiciones de voz a fricativas reales, voz ruidosa, presión de CPU
y sesiones largas. Debe revisarse especialmente la compensación de nivel y la
calidad con desplazamientos extremos. No se midió Signalsmith Stretch; no hay
comparación de calidad ni rendimiento con esa alternativa.

La cadena existente en `crates/dsp/src/chain.rs` mezcla bypass directo con
procesado sin compensar esta latencia y reinicia el procesador al finalizar el
fundido. La integración del efecto necesitará resolver ese bypass fuera del
alcance de esta rama; no se modificó `crates/dsp`.