# Fase 4 — mediciones de pitch y formantes

## Voces de pitch más extremas y distintas entre sí

**Alcance medido** (`print_pitch_and_formant_reach`, vocal de 120 Hz con un
pico de envolvente en 1.200 Hz). Pitch ±12 llega exactamente (F0 −12,00 y
+12,00 st con cualquier formante). La envolvente se desplaza lo pedido en todo
el rango: con pitch 0, formantes −12/−9/−6/−3/+3/+6/+9/+12 miden −12,00,
−8,84, −6,17, −3,86, +3,16, +5,83, +9,19 y +12,00 st. Las desviaciones caben
en la resolución de la medida (la envolvente solo se muestrea en los
armónicos de salida); con pitch +12 y formantes −12 el pico más cercano cae
en 480 Hz (−15,86 st) por esa razón. El control funcionaba: las voces se
parecían porque los valores eran pequeños y cercanos entre sí.

**Valores** (pitch / formantes en semitonos):

| Voz | Antes | Después | Resto |
|---|---|---|---|
| high | +3 / +2 | +5 / +2,5 | — |
| deep | −3 / −2 | −5 / −2,5 | — |
| chipmunk | +7 / +6 | +12 / +9 | — |
| giant | −6 / −5,5 | −5 / −9 | reverb 0,65→0,85 tamaño, 1,4→2,0 s, pre-delay 25→45 ms, mezcla 0,22→0,25 |
| demon | −5,5 / −4,5 | −12 / −6 | anillo 32→30 Hz y 0,35→0,25; sin delay ping-pong; reverb oscura (amortiguación 0,7→0,85, 2,0→2,5 s, mezcla 0,35→0,30) |
| child | +4,5 / +5 | +7 / +6 | — |
| elder | −2,5 / −1,5 | +1 / −3 | banda de radio sin cambios |

Criterio: high y deep son naturales (los formantes se mueven la mitad que el
tono); chipmunk sube una octava con garganta diminuta; giant mueve sobre todo
los formantes (cuerpo enorme) con sala; demon tiene la mayor caída de tono y
un gruñido de anillo de baja frecuencia en una reverberación oscura; child
mueve formantes casi tanto como el tono (garganta pequeña); elder alarga la
garganta sin bajar el tono. `pitch_voices_are_ordered_and_clearly_apart`
fija ese orden y al menos 2 st de distancia entre cada par.

**Calidad en los ajustes nuevos** (`print_character_voice_quality`, vocal
exigente a 110 y 200 Hz; límites de regresión: 3,5 dB, 4 %, 0,5 %):

| Voz | Ondulación | Caídas | Residuo | Error de F0 |
|---|---:|---:|---:|---:|
| high +5/+2,5 | 2,27–2,46 dB | 0 | 1,25–2,57 % | < 0,1 % |
| deep −5/−2,5 | 1,84–1,87 dB | 0 | 0,82–1,70 % | < 0,1 % |
| chipmunk +12/+9 | 2,16–2,60 dB | 0 | 1,49–3,08 % | < 0,1 % |
| giant −5/−9 | 1,66–2,03 dB | 0 | 0,75–1,84 % | < 0,1 % |
| demon −12/−6 | 1,54–2,32 dB | 0 | 0,13–0,30 % | < 0,1 % |
| child +7/+6 | 1,81–1,95 dB | 0 | 2,18–2,56 % | < 0,1 % |
| elder +1/−3 | 1,82–2,08 dB | 0 | 1,21–2,87 % | 0,1 % |

Las bajadas grandes no miden peor: −12 es el caso más limpio porque cada grano
coincide con un periodo de cada dos. Entre candidatas para demon, −10/−6 midió
3,06–3,35 dB y −9/−5 2,83–2,87 dB, por eso se eligió −12. Estas métricas son
de vocales sintéticas estables; **no miden aspereza ni naturalidad**, y nadie
ha escuchado los ajustes nuevos con voz real.

## Sonidos sordos ("s", siseo, aire) — zumbido eléctrico corregido

**Causa medida.** Con cualquier voz de pitch, el ruido sordo se sintetizaba con
granos de un periodo fijo de 160 Hz (o el último periodo sonoro, retenido
80 ms), separados `periodo / ratio` y con ventanas Hann de un periodo que casi
no se solapan. Eso modula en amplitud el ruido a 160·ratio Hz: un zumbido. La
nueva prueba `pitch_unvoiced.rs` mide el espectro de modulación de la
envolvente (x²) en 100–400 Hz respecto del de la entrada, el cociente
pico/mediana de ese espectro en 60–500 Hz (una línea espectral indica
zumbido), la autocorrelación normalizada de la señal y de su envolvente en
retardos de periodos de 60–480 Hz, el nivel y la ventana de 5 ms más baja.
Antes del cambio, con ruido blanco, rosa y una "s" sintética (ruido de
4–10 kHz) a pitch ±3, ±7 y ±12:

| Medida | Antes | Después |
|---|---:|---:|
| Energía de modulación 100–400 Hz | −2,0 a +19,8 dB (blanco y "s": +5,7 a +19,8) | 0,0 dB |
| Pico/mediana de modulación | 13–653 | 1,3–2,4 (igual que la entrada) |
| Autocorrelación de la envolvente | +0,21 a +0,46 | 0,00 |
| Ventana de 5 ms más baja / entrada | 0,21–1,13 | 1,00 |
| Nivel | ±0,1 dB | ±0,0 dB |

**Cambio.** El ruido sordo tiene ahora su propia ruta: se conserva el
espaciado de análisis (sin repetir ni descartar, ratio 1), no se alinea con
picos, no se resta la media y las ventanas Hann abarcan dos saltos de 10 ms,
de modo que su suma es plana. Con formantes neutros la ruta reconstruye la
entrada exactamente. Con formantes, los granos se remuestrean; dos granos
vecinos ya no son idénticos, así que cada solapamiento se normaliza con la
correlación medida entre ambos (suma en amplitud si son iguales, en potencia
si no están correlacionados). Además, al remuestrear, granos vecinos reutilizan
muestras con un retardo fijo, lo que medía +0,66 de autocorrelación a +12/+12
(un peine con "tono de repetición"); un desplazamiento aleatorio por grano,
proporcional a |ratio − 1| y de hasta un salto, lo deja en +0,02. Las rutas
sonora y sorda se cruzan con potencia constante: 3 ms al entrar en voz (para no
dejar oír la voz original al empezar una palabra) y 10 ms al salir. La
retención del periodo sonoro baja de 80 a 30 ms: el detector va unos 23 ms
por delante de la fuente sintetizada, así que el cambio cae cerca del final
real de la vocal. La compensación de nivel aprende solo con la ruta sonora y
se mantiene durante el ruido.

Con formantes (0/+4, +5/+3, −5/−4, ±12/±12), el ruido no muestra periodicidad
(pico/mediana ≤ 2,2, autocorrelación ≤ +0,06 con retardos escalados por el
factor de formante); el nivel queda dentro de 1 dB de lo esperado. Lo esperado
descuenta lo que el desplazamiento empuja por encima de Nyquist (ruido blanco
a +12: −3,65 dB), y la modulación lenta extra de un ruido comprimido en una
banda más estrecha (hasta +3 dB al bajar una octava).

En vocal → "s" → vocal a pitch ±7 y ±12 con formantes −3/0/+3: las vocales
mantienen el tono pedido (±2 %), no hay huecos (ventana de 20 ms más baja ≥
0,83 de la entrada), ni saltos de nivel (10 ms más fuertes ≤ 1,06), y la
periodicidad de la envolvente en la fricativa pasó de +0,25–0,46 a ≤ +0,015.
Las pruebas de inicio de voz (`pitch_onset.rs`) dan las mismas cifras que
antes porque la planificación de granos sonoros sigue siendo continua.

Pruebas sustituidas: las que exigían que el ruido sordo **difiriera** de la
entrada retardada (`even_tiny_nonzero_pitch_or_formant_processes_unvoiced_audio`,
`noise_burst_is_transformed_without_dropouts`,
`unvoiced_noise_is_transformed_at_extreme_pitch` y la comprobación final de
`changing_pitch_and_voiced_unvoiced_transitions_recover`) codificaban el diseño
anterior. Ahora exigen nivel ±1 dB y continuidad. **Sin verificar de oído**:
fricativas reales, voz susurrada y el cruce en consonantes sonoras (z, v).

## Investigación de calidad posterior — error de octava del detector corregido

**Resultado:** la causa medida era el detector de tono, no el motor PSOLA. El
umbral con el que elegía el periodo estaba pegado a la mejor coincidencia
(`mejor × 1,25 + 0,01`); cuando dos pulsos glotales consecutivos difieren un
poco, como en cualquier voz real, el doble del periodo coincide mejor que el
periodo y el detector bajaba una octava de forma intermitente. PSOLA recibía
entonces un periodo doble y duplicaba o descartaba ciclos: de ahí la
ondulación, las caídas y el tono de salida equivocado. A 90 Hz no ocurría
porque el doble del periodo queda fuera del rango de 60 a 500 Hz.

El detector ahora acepta el primer mínimo que no sea más de 0,05 peor que el
mejor, y considera sonoro todo lo que quede por debajo de 0,30 (antes 0,15,
que dejaba fuera voces con aire). Con la señal exigente:

| F0 | Ondulación antes | Ondulación después | Caídas bajo −3 dB | Residuo antes | Residuo después |
|---:|---:|---:|---:|---:|---:|
| 90 Hz | 1,87–2,72 dB | 1,87–2,72 dB | 0 → 0 | 0,22–2,08 % | 0,22–2,08 % |
| 160 Hz | 5,47–7,03 dB | 1,93–2,81 dB | 1–6 → 0 | 22,39–44,80 % | 1,05–2,24 % |
| 250 Hz | 5,40–6,58 dB | 2,39–3,06 dB | 1–4 → 0 | 20,93–52,29 % | 1,12–1,68 % |

El tono de salida pasa de errores de varios puntos porcentuales a menos del
0,1 %. La ondulación restante se acerca a lo que impone la propia señal: sus
pulsos alternan ±10 % (1,7 dB entre vecinos), así que el objetivo inicial de
1,5 dB no era alcanzable con este estímulo. `pitch_quality.rs` queda como
prueba de regresión con límites de 3,5 dB, ninguna caída, 4 % de residuo y
0,5 % de error de tono.

Se probó además rehacer PSOLA con ventanas de dos intervalos de síntesis,
normalización por el peso acumulado y sin compensación de nivel. No mejoró las
mediciones (1,3–3,1 dB), perdía hasta 6 dB de nivel en algunos casos y anulaba
tonos puros al subir una octava, así que se descartó. Latencia y coste de CPU
no cambian. **Nadie ha escuchado todavía el resultado con voz real.**

### Mediciones previas a la corrección

Se añadió `pitch_quality.rs` para medir un segundo estable a 48 kHz con
vocales sintéticas de 90, 160 y 250 Hz, pitch −7, −3, +3 y +7 y formantes
−3, 0 y +3. La envolvente es RMS en dos periodos nominales, muestreada cada
milisegundo; se informa su intervalo pico a pico y su desviación RMS en dB
respecto de la mediana. Las caídas se cuentan respecto de esa mediana. La
envolvente suavizada puede ocultar cortes más breves que la ventana.

Una señal exigente usa pulsos asimétricos, resonadores, vibrato, aspiración y
alternancia de amplitud de ±10 % entre ciclos. Es un estímulo de estrés, no
un modelo fisiológico validado. Para las doce combinaciones por frecuencia:

| F0 | Ondulación pico a pico | Caídas bajo −3 dB | Caídas bajo −6 dB | Residuo espectral |
|---:|---:|---:|---:|---:|
| 90 Hz | 1,87–2,72 dB | 0 | 0 | 0,22–2,08 % |
| 160 Hz | 5,47–7,03 dB | 1–6 | 0 | 22,39–44,80 % |
| 250 Hz | 5,40–6,58 dB | 1–4 | 0 | 20,93–52,29 % |

El residuo es energía fuera de bandas armónicas estimadas localmente; incluye
aspiración, modulación, filtración espectral y errores del estimador, y omite
distorsión dentro de las bandas. No es una medición directa de calidad audible.
El peor caso, 160 Hz con +7 semitonos y formantes neutros, medía 7,03 dB y
cinco caídas bajo −3 dB.

En un experimento, ampliar las ventanas y normalizar sus pesos redujo ese caso
a 4,35 dB y ninguna caída, sin cumplir el límite. Otras variantes de marcas y
suavizado tampoco lo cumplieron y se retiraron. Un prototipo aislado de
Signalsmith con bloques de 2.560 muestras e intervalo de 640 midió 53,33 ms
de latencia de impulso neutral y 0,77–1,08 % de un núcleo; la integración
experimental dio 6,51 dB y 17 caídas en el mismo caso y produjo regresiones
en otras pruebas. Se retiró y no se añadió la dependencia. Con el detector
equivocado de octava ningún motor podía medir bien, lo que explica estas cifras.

## Estado y alcance

Prototipo en Rust puro, sin dependencias nuevas: detector YIN decimado,
TD-PSOLA y remuestreo de granos con filtro de 32 coeficientes para formantes.
Pitch y formantes usan controles atómicos independientes, con rampas. En
estéreo cada canal tiene su propia detección; si ambas frecuencias coinciden,
comparten la posición de granos, con transición suave. Si no coinciden se
procesan por separado. Con cualquiera de los controles activo, los segmentos
no sonoros pasan por la ruta de ruido descrita arriba (sin cambio de tono,
solo de formantes); el último periodo válido se conserva 30 ms. El análisis
se hace sobre la entrada actual y la síntesis sobre el historial, usando el
retardo de 40 ms como anticipación. No se mezcla la señal directa en la ruta
activa. El procesador mantiene la síntesis preparada aun con controles
neutros; tras volver a cero espera hasta 20 ms por un cambio suave a la ruta
directa, después de la rampa de parámetros. En reposo neutral la salida es
exactamente la entrada retardada. Al activar el procesamiento durante una
señal, se aplica una corrección de continuidad de 8 ms calculada a partir de la
última muestra de salida: si antes estaba neutral, esa muestra procede de la
señal directa. No es un fundido continuo de audio directo, pero sí deja una
contribución derivada de esa muestra durante la transición.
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
instancias. Con −12 semitonos, la primera diferencia apareció a 1.928 muestras
y la mayor a 1.993 (40,17 y 41,52 ms). Con +5, aparecieron a 1.292 y 2.041
(26,92 y 42,52 ms). Son resultados de esa señal, no cotas generales; por tanto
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
| 160 Hz | −12 | 0 | 57,053 µs | 0,571 % | 146,700 µs |
| 160 Hz | 0 | 0 | 54,777 µs | 0,548 % | 100,600 µs |
| 160 Hz | +12 | 0 | 67,075 µs | 0,671 % | 116,100 µs |
| 160 Hz | 0 | −12 | 110,434 µs | 1,104 % | 223,600 µs |
| 160 Hz | 0 | +12 | 108,080 µs | 1,081 % | 188,900 µs |
| 160 Hz | −12 | +12 | 109,891 µs | 1,099 % | 230,300 µs |
| 160 Hz | +12 | +12 | 173,830 µs | 1,738 % | 301,200 µs |
| 60 Hz | −12 | +12 | 110,829 µs | 1,108 % | 399,900 µs |
| 500 Hz | +12 | +12 | 172,460 µs | 1,725 % | 355,100 µs |
| Ruido/voz alternos | −12 | 0 | 64,882 µs | 0,649 % | 172,800 µs |
| Ruido/voz alternos | +12 | +12 | 224,411 µs | 2,244 % | 701,300 µs |
| Ruido/voz alternos | −12 | −12 | 161,808 µs | 1,618 % | 381,200 µs |

Las filas "ruido/voz alternos" (añadidas con la ruta de ruido) alternan ruido y
voz cada 100 ms: durante cada fundido corren las dos rutas. Tras ese cambio la
ruta sonora sigue costando lo mismo que antes.

No se midió la carga completa de la aplicación ni el peor caso en estéreo o con
un juego abierto. La prueba de asignaciones y liberaciones pasó en mono y
estéreo, incluyendo cambios de parámetros, `reset` y procesamiento activo
sostenido con pitch y formantes no neutros; no detectó actividad de heap en
esas rutas. No demuestra por sí sola ausencia de todos los fallos de tiempo
real.

## Precisión y artefactos observados

### Inicio de voz tras una pausa

En la versión anterior, el código mezclaba directamente la entrada retardada
cuando el detector no clasificaba voz, y el ruido no sonoro salió idéntico a la
entrada retardada en la prueba sintética. Eso confirma la existencia de la ruta
directa, no que sea la única causa de la percepción del propietario.

Se comparó la misma vocal sintética de 160 Hz tras 200 ms de silencio en la
versión anterior y la actual, mono y estéreo, pitch ±7 y formantes a cero. La
potencia proyectada en la F0 original, relativa a la de la entrada, fue:

| Ventana desde el inicio | Pitch | Antes | Después |
|---|---:|---:|---:|
| 10 ms | −7 | 37,02 % | 5,05 % |
| 10 ms | +7 | 0,70 % | 3,71 % |
| 80 ms | −7 | 0,05 % | 0,16 % |
| 80 ms | +7 | 0,21 % | 0,05 % |

La proyección de una ventana corta depende de la fase y mezcla frecuencias
próximas: no aísla por sí sola una voz directa y no demuestra mejora audible
en todos los casos. En los 10 ms iniciales, la diferencia RMS respecto de la
entrada retardada, normalizada al RMS de esta, cambió de 0,5019 a 1,0483 con
−7 y de 1,1235 a 1,0025 con +7; tampoco equivale a medir separación de voces.
Una prueba adicional requiere salida distinta de la señal directa en ruido,
con nivel y continuidad acotados. No sustituye una escucha con voz real.

Para una vocal sintética de 60 Hz y pitch −7, la misma proyección fue 41,14 %
en los primeros 10 ms y 1,19 % en 80 ms. En 10 ms no llega a completarse un
ciclo de 60 Hz, por lo que la proyección no separa bien frecuencias próximas.
Al activar +7 durante una vocal sostenida de 160 Hz, la proyección de la F0
original en los 20 ms siguientes fue 53,14 %, con un salto máximo de 0,027 en
la ventana comprobada. La rampa y los granos anteriores afectan ese resultado;
no determina si se percibe una voz doble y requiere escucha.

### Mediciones anteriores repetidas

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
- En un tono armónico de 160 Hz, el RMS fue 0,331210 a cero, 0,331211 a −2 y
  0,331182 a +2 semitonos con la compensación activada. En una senoide de
  120 Hz, formantes −12 conservó el 89,7 % del RMS neutral; el tope de ganancia
  impide garantizar nivel constante para cualquier entrada. La compensación
  puede alterar transitorios y debe evaluarse con voz real.
- En una senoide de 120 Hz, el diagnóstico de `pitch_gain.rs` estimó la potencia
  fuera de la componente sinusoidal de F0 solicitada: 52,6 % a −2, 28,5 % a +2,
  83,3 % a −12 y 0,056 % a +12 semitonos. Incluye armónicos esperables de PSOLA,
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

El procesador ya está conectado en `crates/core-service/src/modules.rs`. La
cadena de `crates/dsp/src/chain.rs` mantiene señal directa durante el
calentamiento al reactivar un slot y la mezcla con el procesado sin compensar
su latencia durante el fundido de bypass. Esa ruta independiente puede dejar
oír la señal directa al activar el efecto y no se ha medido con voz real. No se
modificó `crates/dsp`: el bypass está fuera del alcance de esta corrección.