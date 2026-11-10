# Fase 0 — Mediciones y conclusiones

> Documento vivo. Cada sección indica qué está **medido**, qué es **hipótesis** y qué sigue **pendiente**.

## Estado de las tareas

| Tarea | Estado | Notas |
|---|---|---|
| 0.1 Descriptores USB | Parcial | Descriptores HID volcados; confirmado UAC 1, captura mono y firmware 1.00. Faltan las Feature Units (nodo compuesto en `USBTreeView`). |
| 0.2 HID pasivo | Hecho | El mute y las perillas no emiten reportes HID. Falta ver cómo se manifiesta el mute (UAC o silencio). |
| 0.3 Captura USB | Pendiente | Pista nueva: el chip es de MV-SILICON. |
| 0.4 Prototipo WASAPI | Hecho | 22,6 ms hasta `CABLE Input`; VB-Cable agrega 61–73 ms. Falta probar su ajuste de latencia. |
| 0.5 Loopback por proceso | Hecho | Viable en los modos incluir y excluir. |
| 0.6 Prueba de Discord | Pendiente | Requiere 0.7 y la medición de 0.4. |
| 0.7 VB-Cable | Hecho | Instalado a 48 kHz; Wave Link desinstalado. |
| 0.8 Prototipo de voz IA | Pendiente | — |
| 0.9 CI | Parcial | Workflow creado. Falta verlo pasar en GitHub. |

## Períodos de WASAPI en modo compartido (2026-11-10)

**Medido** con `cargo run -p fs-latency-probe -- devices`.

| Dispositivo | Formato de mezcla | Período del motor (mín. / por defecto) |
|---|---|---|
| Microphone (fifine Microphone), captura | 48 kHz, 2 canales, float 32 | 480 / 480 muestras (10 ms) |
| Audifonos PRO, reproducción | 48 kHz, 2 canales, float 32 | 480 / 480 muestras (10 ms) |
| Resto de endpoints (monitores, Elgato) | 48 kHz, 2 canales, float 32 | 480 / 480 muestras (10 ms) |

Conclusiones:

- **Ningún dispositivo baja de 10 ms en modo compartido.** `IAudioClient3` informa un período fijo de 480 muestras (mínimo = máximo). `GetDevicePeriod` anuncia un mínimo de 3 ms, pero ese valor solo aplica al modo exclusivo, que está descartado.
- La opción de "bajo período" de `IAudioClient3` no aporta nada en este equipo. La tarea 1.3 puede usar la inicialización normal.
- El bloque de trabajo del motor será de **480 muestras**, que coincide con la trama de RNNoise.
- Windows presenta el K688 como **2 canales**, pero el dispositivo es mono (confirmado con USBTreeView el 2026-11-11): Windows duplica el canal. El motor puede quedarse con uno solo.
- Todos los dispositivos están a 48 kHz: no hace falta conversión de frecuencia, solo compensar la deriva entre relojes.

**Presupuesto de latencia (estimación, falta medirla):** 10 ms de captura + 10 ms de reproducción + la cola intermedia + el buffer interno de VB-Cable. El mínimo teórico ronda los 20 ms sin contar VB-Cable ni efectos, así que la meta original de "menos de 20 ms de punta a punta" queda descartada con datos.

### Mediciones con audio real (2026-11-11)

**Medido** con `latency-probe run`, K688 como captura.

| Destino | Modo | Duración | Período de render | Cola (media) | Relleno de render | Latencia estimada | Cortes |
|---|---|---|---|---|---|---|---|
| Audifonos PRO | normal | 10 s | 10 ms | 10,2 ms | 22,0 ms | **42,2 ms** | 0 |
| CABLE Input | normal | 60 s | 10 ms | 10,1 ms | 22,0 ms | **42,1 ms** | 0 |
| CABLE Input | bajo período | 30 s | 2,67 ms | 9,2 ms | 5,8 ms | **25,0 ms** | 5 (160 muestras) |

La latencia estimada es período de captura + cola + relleno de render. **No incluye** el retardo del ADC y del USB, el buffer interno de VB-Cable (de `CABLE Input` a `CABLE Output`) ni lo que agregue Discord.

Conclusiones:

- **Los 42 ms del modo normal son un artefacto del prototipo**, no un límite del sistema: el prototipo llena siempre el buffer completo de render (22 ms). Escribiendo solo un período por evento, el relleno baja a unos 10 ms y el total queda cerca de **30 ms**.
- **`CABLE Input` acepta períodos de 128 muestras (2,67 ms) en modo compartido**; el K688 y los audífonos no. Con el render en bajo período, el total baja a **25 ms**, pero hubo 5 cortes: la captura entrega bloques de 480 muestras y el render pide de a 128, así que la cola necesita un colchón mayor al arrancar.
- **Presupuesto propuesto:** 25–30 ms del micrófono a `CABLE Input` con la cadena vacía. Queda por medir el buffer interno de VB-Cable.
- **Deriva de relojes K688 ↔ VB-Cable:** +0,04 muestras/s en 60 s, prácticamente nula en esa ventana. Es una muestra corta: la compensación de deriva de la tarea 1.5 sigue siendo necesaria, pero puede ser suave.
- La única discontinuidad que informa WASAPI es la del arranque.

### Segunda ronda: relleno de render corregido (2026-11-11)

El prototipo ahora mantiene en el render solo un período de audio en cola (`--render-periods 1`) y espera, antes de reproducir, a tener en la cola un período de captura más una petición de render.

| Destino | Modo | Cola (media) | Relleno de render | Latencia estimada | Cortes |
|---|---|---|---|---|---|
| CABLE Input | normal (30 s) | 20,0 ms | 10,0 ms | **40,0 ms** | 0 |
| CABLE Input | bajo período (30 s) | 9,9 ms | 2,7 ms | **22,6 ms** | 0 |

- **El modo de bajo período hacia `CABLE Input` es el ganador: 22,6 ms y sin cortes.** Los 5 cortes de la primera ronda se debían al arranque y desaparecieron con la nueva regla de cebado.
- En modo normal el total apenas bajó (40 ms): el relleno bajó a 10 ms, pero la regla de cebado deja 20 ms fijos en la cola cuando los períodos de captura y render coinciden. Con una regla específica para períodos iguales debería acercarse a 30 ms. Es un detalle del prototipo, no del sistema.
- El K688 entrega los dos canales idénticos bit a bit (comprobado en 10 s de captura), coherente con que sea mono.

### Retardo interno de VB-Cable (2026-11-11)

**Medido** con `latency-probe cable-loop`: un clic por segundo enviado a `CABLE Input` y detectado en `CABLE Output`, 10 clics por prueba, con un error esperado de un período de buffer (unos 10 ms).

| Modo de render | Mínimo | Media | Máximo |
|---|---|---|---|
| Normal (período de 10 ms) | 72,1 ms | **73,4 ms** | 75,1 ms |
| Bajo período (2,67 ms) | 59,8 ms | **61,0 ms** | 61,5 ms |

- **VB-Cable agrega entre 61 y 73 ms por sí solo**, más que todo nuestro tramo. Es el componente dominante de la latencia.
- **Latencia total estimada del micrófono a la app que escucha `CABLE Output`: unos 85 ms** (22,6 ms + 61 ms) en el mejor caso medido, sin contar el ADC, el USB ni la red de Discord.
- **Hipótesis a probar:** VB-Cable tiene un ajuste de latencia máxima en su panel de control (`VBCABLE_ControlPanel.exe`, opción *Max Latency*, 7168 muestras por defecto). Reducirlo debería bajar este retardo. Lo cambia el dueño y se vuelve a medir con `cable-loop`.
- Para voz en una llamada, 85 ms no se nota al hablar. Sí se notaría en el monitoreo, pero el monitoreo no pasa por VB-Cable: va directo a los audífonos.

### Mute táctil

`latency-probe mute-watch` ya permite comprobar cómo se manifiesta el mute: vigila el estado de mute y el volumen del endpoint (solo lectura) y detecta el silencio digital en la captura. Estado inicial observado: mute desactivado, volumen al 95 %. **Pendiente:** ejecutarlo mientras el dueño toca el mute.

## HID (2026-11-10)

**Medido** con `cargo run -p fs-hid-monitor -- list`. Los descriptores completos están en `docs/protocol-k688.md`.

- Las dos interfaces HID (`MI_03` y `MI_04`) se abren sin problemas en modo no exclusivo.
- `MI_03` es un byte con 8 botones multimedia estándar. No tiene campos para las perillas.
- `MI_04` es un túnel opaco de 256 bytes de entrada y de salida, con un feature report de 8 bytes.
- En 5 segundos de escucha, sin tocar el micrófono, no llegó ningún reporte.
- El fabricante USB es `MV-SILICON`.

**Hipótesis:** el canal `MI_04` podría ser el protocolo de ajuste de DSP del fabricante del chip, no un canal de firmware. Hay que confirmarlo en la tarea 0.3 antes de sacar conclusiones. La regla de no escribir no cambia.

### Mute táctil y perillas (2026-11-11)

**Medido:** 30 segundos de `monitor` mientras el dueño tocaba el mute y giraba las dos perillas. **No llegó ningún reporte** por ninguna de las dos interfaces.

Conclusiones:

- El mute táctil y las perillas **no se informan por HID**. Los botones multimedia del descriptor de `MI_03` son genéricos del chip y el K688 no los usa.
- Las perillas son, casi con seguridad, analógicas o internas del firmware: la app no puede leer su posición. La pantalla Dispositivo debe guiar la ganancia con el medidor ("zona verde"), como preveía la propuesta.
- Para detectar el mute quedan dos vías: el estado de mute UAC (`IAudioEndpointVolume`) o el silencio digital en la captura. **Pendiente:** comprobar cuál cambia al tocar el mute.

## Loopback por proceso (2026-11-11)

**Medido** con `tools/loopback-probe`. Veredicto: **la captura de audio por proceso funciona desde Rust** con el crate `windows` 0.62, en los dos modos.

- **Incluir** capturó solo el proceso elegido; **excluir** capturó todo lo demás. Se comprobó con tres capturas simultáneas: "incluir Chrome" y "excluir la fuente de prueba" dieron niveles idénticos segundo a segundo.
- **Formatos que funcionan:** 48 kHz estéreo float 32 y 44,1 kHz estéreo PCM 16, con un `WAVEFORMATEX` simple. `GetMixFormat` no sirve en este cliente: el formato lo elige la app.
- **Flags:** `AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK` en modo compartido. El modo por eventos funciona (un evento por paquete).
- **Paquetes:** siempre de 10 ms (480 muestras a 48 kHz). La lectura llega entre 9 y 12 ms después de la marca de tiempo del paquete.
- `GetDevicePeriod` y `GetStreamLatency` no están implementados en este cliente (`E_NOTIMPL`).

Cosas a tener en cuenta en la Fase 6:

- Un proceso que no suena entrega igual un flujo continuo de ceros, **sin** la marca de silencio. Hay que detectar el silencio por contenido.
- Un PID inexistente no da error: se captura silencio. La app debe validar el PID.
- Cada vez que el proceso capturado abre un flujo de audio nuevo faltan unos 20 ms de reloj, sin ninguna marca de discontinuidad. Esos huecos se detectan con las marcas de tiempo QPC, no con la posición del dispositivo.
- En el crate `windows` 0.62, `PROPVARIANT` libera su contenido al destruirse. Como el blob de activación es prestado, hay que envolverlo en `ManuallyDrop` o se corrompe la memoria.

**Sin verificar:**

- **Si la captura depende del dispositivo de salida al que reproduce el proceso.** Todas las sesiones estaban en la salida principal. Es justo la duda de la tarea 0.6 (qué capta Discord de lo que nuestra app envía a `CABLE Input`) y sigue abierta.
- Si incluir un proceso raíz capta el audio de sus procesos hijos (navegadores).
- Capturas largas y deriva de reloj.

## Entorno

- **2026-11-11:** VB-Cable instalado (`CABLE Input`, `CABLE In 16ch` y `CABLE Output`, todos a 48 kHz) y Wave Link desinstalado: ya no hay endpoints de Elgato. Tarea 0.7 completa.

## CI

Workflow en `.github/workflows/ci.yml` (Windows, frontend + fmt + clippy + tests). **No verificado en GitHub**: se ejecutará con el primer push o pull request hacia `development`.
