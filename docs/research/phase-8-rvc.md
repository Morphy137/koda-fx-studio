# Fase 8 — Riesgo RVC (tarea 0.8)

> **Descartado (2026-11-19).** Tras escuchar las conversiones corregidas, el dueño las juzgó metálicas, robóticas y poco parecidas al personaje, además de unos 230 ms de retraso en tiempo real. La voz IA (8.3–8.5) se descarta y el proyecto apuesta por efectos ajustables. El código (`tools/rvc-bench`, `tools/rvc-export`, rama `feature/rvc-bench`) no se fusionó; este informe queda como registro de las mediciones y del diagnóstico.

Estado: **mediciones reales en reposo completas** (modelos RVC v2 reales, voz real del dueño). Falta solo la medición con un juego abierto (comando al final); el GO es firme para reposo y provisional bajo carga.

## Pregunta

¿Puede un RVC v2 (HuBERT/ContentVec + RMVPE + sintetizador) correr en la RX 9060 XT (RDNA4) con
ONNX Runtime + DirectML dentro de un presupuesto de **≤ 300 ms de latencia extremo a extremo**, incluso con un
juego usando la GPU? Si no, ¿qué plan B toma la tarea 8.3?

## Método

- Herramienta: `tools/rvc-bench` (Rust, `ort` 2.0.0-rc.15 con `directml` + `download-binaries`, la misma versión
  fijada en el workspace para 8.1). Modelos exportados con `tools/rvc-export` (README con pasos y versiones).
- Pipeline por bloque (audio a 16 kHz): ventana = contexto izquierdo + bloque → **content** (`[1,N]`→`[1,N/320,768]`,
  duplicado a 100 Hz) y **pitch** (RMVPE, salience `[1,N/160+1,360]` → f0 local-average + cubeta 1..255) →
  **synth** (`phone,pitch,pitchf,ds,rnd` → audio al `synth_sr`). Se mide cada etapa (media, p95, máx),
  el *glue* en CPU, el total y el **RTF** = total medio / duración del bloque.
- Bloques 100/200/300/500 ms, contexto 400 ms por defecto (`--context-ms`). Las ventanas tienen forma fija por
  configuración; en DirectML las sesiones se crean con formas fijadas (`with_dimension_override`), porque DML
  recompila el grafo ante formas nuevas. Se reporta el **tiempo de creación de sesión** y la **primera
  inferencia** (calentamiento / compilación DML) aparte de la estadística en régimen.
- DML: `HighPerformance`, ejecución secuencial, sin memory pattern, sin caer a CPU en silencio (`error_on_failure`).
  CPU: ORT con optimización completa.
- `--load`: repite la medición a ritmo de tiempo real durante `--duration-secs` mientras el dueño juega
  (`--label "Juego"`); cuenta bloques que no llegan a tiempo (*misses*).
- Estimación de latencia: `bloque + p95(total) + 40 ms` (captura, reproducción, crossfade; parámetro `--io-overhead-ms`).
  No incluye el buffer WASAPI de salida real: se mide en 8.3.

### Validación del pipeline (sintético, NO representativo)

`rvc-bench --synthetic` con grafos de pesos aleatorios y las mismas formas: el pipeline corre de punta a punta
en DirectML (la RX 9060 XT carga el EP; sesión ~100–370 ms, primera inferencia ~12 ms) y en CPU.
Los tiempos (≈1 ms/bloque) no dicen nada del rendimiento real.

## Resultados reales (reposo)

Modelos: HuBERT base (`hubert_base.pt`) + RMVPE + voz RVC v2 40k "Vegeta" (comunitaria), exportados con
`tools/rvc-export` (Python 3.12, torch 2.5.1; sin fairseq). Entrada: grabación real del dueño (42 s, 48 kHz estéreo,
bajada a 16 kHz mono). Contexto 400 ms, 100 bloques medidos por configuración, PC en reposo.
Tiempos en ms (media / p95); creación y 1.ª inferencia en ms. Latencia est. = bloque + p95 + 40.

| Dispositivo | Bloque | Creación | 1.ª inf. | Content | Pitch | Synth | Total media/p95 | RTF | Misses | Latencia est. |
|---|---|---|---|---|---|---|---|---|---|---|
| DirectML (RX 9060 XT) | 100 | 2215 | 36 | 2.6 | 3.0 | 14.5 | 20.1 / 20.4 | 0.20 | 0/100 | 160 |
| DirectML | 200 | 2304 | 39 | 2.8 | 3.0 | 17.6 | 23.5 / 24.2 | 0.12 | 0/100 | 264 |
| DirectML | 300 | 2437 | 46 | 4.0 | 3.9 | 19.4 | 27.4 / 28.2 | 0.09 | 0/100 | 368 |
| DirectML | 500 | 2362 | 54 | 4.2 | 3.9 | 25.2 | 33.3 / 34.5 | 0.07 | 0/100 | 575 |
| CPU | 100 | 1941 | 133 | 23.8 | 21.7 | 95.9 | 141.4 / 182.1 | 1.41 | 100/100 | 322 |
| CPU | 200 | 1851 | 207 | 31.1 | 26.7 | 148.8 | 206.6 / 235.1 | 1.03 | 87/100 | 475 |
| CPU | 300 | 2042 | 245 | 33.9 | 28.9 | 173.1 | 235.9 / 241.6 | 0.79 | 0/100 | 582 |
| CPU | 500 | 1909 | 291 | 40.1 | 28.5 | 216.7 | 285.4 / 289.6 | 0.57 | 0/100 | 830 |

Observaciones:

- En GPU el sintetizador domina (~70 %) y el coste casi no depende del bloque (pesa más el contexto de 400 ms):
  **los bloques cortos son baratos**. A 200 ms el p95 es 24 ms (RTF 0.12).
- La CPU no sostiene tiempo real a 100–200 ms: no es una opción salvo degradado a ≥ 300 ms (latencia > 580 ms).
- Creación de sesión (~2.3 s con formas fijas) y primera inferencia (~40–55 ms): hacerlas al activar el efecto,
  nunca en el hilo de audio. Sin fijar formas (`--dynamic-shapes`) la primera inferencia en DirectML sube a ~360 ms.

### Calidad: el primer render sonaba mal (diagnóstico)

El dueño escuchó `out-vegeta-200ms.wav` y sonaba "bastante mal". Se separó pipeline de ajustes de streaming con una
**referencia**: el `Pipeline` offline del propio RVC WebUI (PyTorch, CPU, `tools/rvc-export/reference_infer.py`;
índice 0.66, rmvpe, protect 0.33, transposición 0, rms_mix 0.25) → `models/rvc/ref-webui.wav`.
Como no se puede evaluar a oído desde aquí, se usa una métrica proxy (`tools/rvc-export/compare_wav.py`): distancia
log-mel (dB, menor = más cercano a la referencia) tras alinear y normalizar nivel. **No es una nota de calidad**: el
veredicto final es la escucha del dueño. Ruido de la propia métrica ≈ ±0.3 dB entre configuraciones de streaming
parecidas; entre dos renders one-pass del mismo pipeline, 0.07 dB.

**Export verificado** (`tools/rvc-export/verify_onnx.py`, misma entrada en PyTorch y ONNX Runtime): content max |Δ| = 2e-5,
synth corr 0.9996, RMVPE max |Δ| = 1e-6 y 100 % de acuerdo en el argmax. El único fallo real era RMVPE rellenando el mel con
*reflect* en vez de ceros como RVC (error de hasta 0.39 y 75 % de acuerdo): corregido. Capa 12 de 768-d, duplicado ×2 de
las features, mapeo f0→pitch grueso, `sid` y ruido (0.66666) coinciden con RVC.

**Causas, de mayor a menor efecto medido** (one-pass = modelo entero de una vez, solo cambia un ajuste cada vez):

| Cambio | log-mel vs referencia | Veredicto |
|---|---|---|
| Pipeline original (f0 sin rellenar, sin índice, sin normalizar, sin rms_mix) | 3.06 dB | punto de partida |
| + **rellenar f0 no sonoro** con el f0 vecino (RVC lo hace con `np.interp`; antes pasábamos f0 = 0) | 2.48 dB | **causa real** |
| + **recuperación de rasgos** (`voice.index`, 10 000 vectores, k = 8, tasa 0.66) | 2.69 → 2.21 dB | **causa real** |
| + normalizar la entrada a −20 dBFS RMS | 2.15 dB sin ella vs 2.21 con ella | sin efecto medible en esta métrica; se mantiene por robustez |
| + `protect` 0.33 | sin cambio | con el f0 ya rellenado casi nunca actúa (así lo hace RVC) |
| + filtro pasa-altos de 48 Hz | sin cambio | inocuo, se mantiene |
| + `rms_mix` 0.25 (nivel de salida) | — | arregla el salto de nivel ×17 y el pico 0.97 (ver abajo) |

One-pass con todo = **2.21 dB**; el render original = **4.23 dB**. El **streaming** añade el resto: con la entrada completa en
un bloque se llega a 2.2 dB, pero a bloques de 200 ms cae a 3.2–3.7 dB.

| Streaming (bloque 200 ms) | log-mel |
|---|---|
| contexto 400 ms (antes) | 4.19 |
| contexto 1000 ms | 3.5–3.8 |
| contexto 1500 ms + 200 ms de lookahead | 3.50 |
| contexto 2500 ms | 3.2–3.4 |
| lookahead 500 ms (diagnóstico) | 3.54 (casi no ayuda) |
| SOLA ±10 ms | peor que cruce simple (3.7 vs 3.2–3.4) |
| cruce de 40 ms sin SOLA | mejor de los probados |

Conclusiones: (1) el pipeline sí estaba mal (f0 sin rellenar, sin recuperación de rasgos, nivel); (2) con eso corregido, lo
que queda es el contexto: HuBERT es global y con pocos cientos de ms de contexto sus rasgos se degradan. El lookahead no
compensa; SOLA no aportó con este modelo. Nivel: la salida se escala con el envolvente de la entrada (`rms_mix` 0.25) y se
limita suavemente (< 1.0): sin salto ×17 ni recorte.

**Coste y optimización clave.** Contexto largo encarece sobre todo el sintetizador (HiFi-GAN decodifica toda la ventana). Se
exportó `synth_tail<N>.onnx`, que decodifica solo los últimos N frames (como `skip_head` del WebUI): el sintetizador pasa de 88 ms
a 12.5 ms con 2.5 s de contexto, con una calidad equivalente en la métrica (3.36 vs 3.22 dB). Quedan content + pitch (≈ 13 ms con
2 s de contexto) y la recuperación de rasgos en CPU (≈ 25–30 ms por bloque con 8 hilos; candidata a pasar a GPU como matmul).

Nuevas cifras DirectML (RX 9060 XT), voz real, contexto 2000 ms, índice 0.66, `synth_tail`, 100 bloques, reposo.
Latencia est. = bloque + p95 + 40 (cruce) + 40 (E/S):

| Bloque | Content | Pitch | Synth (tail) | Total media / p95 | RTF | Misses | Latencia est. |
|---|---|---|---|---|---|---|---|
| 100 ms | 7.7 | 5.2 | 10.0 | 43.9 / 49.4 | 0.44 | 0/100 | 229 ms |
| 200 ms | 7.6 | 5.1 | 12.8 | 46.9 / 50.9 | 0.23 | 0/100 | 331 ms |
| 300 ms | 8.5 | 5.3 | 15.7 | 51.9 / 55.4 | 0.17 | 0/100 | 435 ms |
| 500 ms | 8.8 | 5.3 | 24.0 | 66.0 / 75.3 | 0.13 | 0/100 | 655 ms |

(El total incluye ≈ 20–30 ms de recuperación de rasgos y pegamento en CPU.) Con el sintetizador completo y 2 s de contexto el
bloque de 100 ms no llega a tiempo real (RTF 1.11): el truncado del sintetizador es imprescindible.

### WAV para comparar (en `models/rvc/`)

1. `ref-webui.wav` — techo de calidad (RVC WebUI offline, 40 kHz).
2. `out-v2-onepass.wav` — nuestro pipeline corregido, un solo bloque (2.21 dB de la referencia).
3. `out-v2-100ms.wav` / `out-v2-200ms.wav` — streaming corregido (contexto 2 s, cruce 40 ms).
4. `out-vegeta-200ms.wav` — render original malo (4.23 dB), para contrastar.

## Criterios de decisión (para 8.3)

| Resultado (p95 total, DML, bloque de 200 ms, contexto 400 ms) | Decisión |
|---|---|
| ≤ 100 ms en reposo **y** ≤ 140 ms con juego, 0 *misses* | **GO** |
| Solo cabe a 300–500 ms | **GO condicionado**: modo "voz con retardo" (≥ 400 ms), no apto para conversación; avisar en UI |
| RTF > 0.7 con juego o *misses* frecuentes | **NO-GO** para el modelo completo → plan B |

Cuentas de latencia: con bloque B y p95 P, extremo a extremo ≈ B + P + 40. Para ≤ 300 ms hace falta B + P ≤ 260,
p. ej. B = 150 y P ≤ 110.

## Veredicto para 8.3: **GO** en GPU con las correcciones (reposo medido; carga con juego pendiente)

Presupuesto (extremo a extremo ≈ bloque + p95 + 40 ms de cruce + 40 ms de E/S):

- **Bloque 100–150 ms, contexto 2000 ms, `synth_tail`, índice 0.66, cruce 40 ms**: ≈ 230–260 ms. Con 200 ms de bloque son ≈ 330 ms:
  fuera del objetivo de 300 ms salvo reducir cruce/E/S.
- El contexto largo es lo que más acerca la calidad a la referencia; sin truncar el sintetizador no cabe en tiempo real.
- Sesiones DirectML con formas fijas (una por tamaño de bloque), creadas al activar el efecto, con calentamiento antes
  de conectarlas; hilo de inferencia aparte (8.1), cola SPSC, crossfade entre bloques.
- Si un bloque no llega a tiempo: repetir el último audio o *bypass* a voz seca, nunca bloquear el hilo de audio.
- Plan B si con juego hay *misses*: reducir contexto (200–300 ms), subir bloque a 300 ms, pitch con el detector propio
  del proyecto en lugar de RMVPE, FP16. La CPU solo como degradado (RTF 1.03 a 200 ms: no llega).
- Pendiente de validar: escucha del dueño de los WAV anteriores y el coste al compartir GPU con un juego. En 8.3 hay que
  exportar un `synth_tail<N>.onnx` por tamaño de bloque (o un modelo con `skip_head` dinámico) y mover el kNN a GPU si hace falta.

## Para reproducir

Ver `tools/rvc-export/README.md` y `tools/rvc-bench/README.md`. Archivos base: `hubert_base.pt` y
`rmvpe.pt` de <https://huggingface.co/lj1995/VoiceConversionWebUI/tree/main> más un `.pth` de voz RVC v2, en `models/rvc/`.

Comando con juego abierto (dejarlo corriendo mientras se juega, con la grabación real; ejecutar desde el worktree `rvc-bench-0df61f` con los modelos en `models/rvc/onnx` o `--models <ruta>`):

```powershell
cd C:\Users\Morphy\Desktop\Morphy\Personal-Projects\Fifine-K688-Software\.claude\worktrees\rvc-bench-0df61f
cargo run --release -p fs-rvc-bench -- --load --duration-secs 120 --device dml --label "NombreDelJuego" --blocks-ms 100 --context-ms 2000 --synth synth_tail16.onnx --sola-ms 0 --xfade-ms 40 --models C:\Users\Morphy\Desktop\Morphy\Personal-Projects\Fifine-K688-Software\models\rvc\onnx --wav C:\Users\Morphy\Downloads\Recording.wav --out C:\Users\Morphy\Desktop\Morphy\Personal-Projects\Fifine-K688-Software\models\rvc\bench-load.md
```

Notas de exportación: Python 3.12 sin fairseq; `hubert_base.pt` se carga con `torch.load(weights_only=True)` permitiendo
solo un stub inerte de `fairseq.data.dictionary.Dictionary` y se convierte a `transformers.HubertModel`.
