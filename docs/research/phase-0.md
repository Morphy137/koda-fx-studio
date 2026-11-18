# Fase 0 — Mediciones y conclusiones

> Documento vivo. Cada sección indica qué está **medido**, qué es **hipótesis** y qué sigue **pendiente**.

## Estado de las tareas

| Tarea | Estado | Notas |
|---|---|---|
| 0.1 Descriptores USB | Hecho | Descriptores HID y UAC documentados: UAC 1.0, captura mono, firmware 1.00, monitoreo directo por hardware. |
| 0.2 HID pasivo | Hecho | El mute y las perillas no emiten reportes HID. Falta ver cómo se manifiesta el mute (UAC o silencio). |
| 0.3 Captura USB | Pendiente | Pista nueva: el chip es de MV-SILICON. |
| 0.4 Prototipo WASAPI | Hecho | 22,6 ms hasta `CABLE Input`; VB-Cable agrega 61–73 ms. Falta probar su ajuste de latencia. |
| 0.5 Loopback por proceso | Hecho | Viable en los modos incluir y excluir. |
| 0.6 Prueba de Discord | Hecho | Discord capta la salida compartida al cable; con modo exclusivo no. Queda el monitoreo (Fase 6). |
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

**Medido** con `latency-probe mute-watch` mientras el dueño tocaba el botón: cada toque deja la captura en **silencio digital** (ceros exactos) y el estado de mute del endpoint **no cambia**. El firmware silencia la señal sin avisar al PC.

- La tarea 7.3 debe detectar el mute por silencio digital. Es la única vía.
- La app puede reflejar el mute físico, pero no controlarlo ni encender el LED.

### Topología de audio del K688

**Medido** con el volcado de USBTreeView (detalle en `docs/protocol-k688.md`):

- USB 1.1 Full-Speed, USB Audio Class 1.0, captura mono.
- Hay una ruta de **monitoreo directo por hardware** (micrófono → jack) con mute y volumen estándar. Si algún día se conectan audífonos al micrófono, daría monitoreo sin latencia, pero de la voz **sin procesar**.
- La interfaz del canal vendor no tiene endpoint de interrupción: solo responde a peticiones. Es un canal de petición y respuesta para una herramienta de PC.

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

### La captura por proceso no depende del dispositivo de salida (2026-11-11)

**Medido:** con `latency-probe` enviando el micrófono **solo** a `CABLE Input` (que no es la salida principal), una captura en modo incluir sobre ese proceso recogió la voz (pico de −15,3 dBFS). El control, un proceso sin audio, dio silencio total (−120 dBFS). Los paquetes llegaron de a 128 muestras, el período de `CABLE Input`.

Conclusión: **el loopback por proceso recoge el audio de un proceso sea cual sea el dispositivo al que lo envía.** Esto tiene dos caras:

- **A favor:** la mezcla Stream podrá capturar apps aunque suenen en dispositivos distintos.
- **En contra (riesgo de Stream Safe confirmado a nivel de mecanismo):** cualquier programa que capture "todo el sistema menos yo" con esta API recogerá también lo que nuestra app envía a `CABLE Input` y al monitoreo, es decir, **la voz del usuario duplicada**. Mover el monitoreo a otra salida no lo evita.

### Prueba real en Discord (2026-11-11)

**Medido** por el dueño en una llamada: con `latency-probe` enviando el micrófono a `CABLE Input` y el usuario **silenciado en Discord**, al compartir **pantalla completa** con audio los demás **oyen su voz a través de la transmisión**.

Conclusión: **Discord, al compartir pantalla completa, captura lo que nuestra app reproduce en `CABLE Input`.** El riesgo de Stream Safe queda confirmado en la práctica: tal como está, la voz del usuario llegaría dos veces (por el micrófono virtual y por el audio de la transmisión).

Vías de solución, por orden de preferencia:

1. **Enviar la voz al cable sin pasar por el motor de audio de Windows.** La captura por proceso se alimenta de los flujos en modo compartido. Un flujo en **modo exclusivo** hacia `CABLE Input` no pasa por ese motor, así que no debería ser capturable. `CABLE Input` es de uso exclusivo de la app, de modo que no afecta la regla de mantener el micrófono compartido. **Hipótesis, por comprobar** con `latency-probe` y `loopback-probe`.
2. **Compartir una ventana** en vez de la pantalla. Lo esperable es que Discord capture solo esa app. **Sin verificar.**
3. **Silenciar el monitoreo mientras se comparte pantalla completa.** El monitoreo va a los audífonos en modo compartido y no hay forma de ocultarlo; la vía 1 no lo cubre.

### Experimento: modo exclusivo hacia `CABLE Input` (2026-11-11)

**Medido** con `latency-probe --exclusive-render` (solo permitido en dispositivos cuyo nombre contiene "CABLE") y `loopback-probe`.

| Comprobación | Modo compartido | Modo exclusivo |
|---|---|---|
| ¿Llega el audio a `CABLE Output`? | Sí | **Sí** (10 de 10 clics; señal del micrófono visible) |
| Captura por proceso, modo incluir sobre nuestro PID | Se oye (pico −46 dBFS) | **Silencio total** (−120 dBFS) |
| Captura "todo menos Discord" (modo excluir) | Se oye (pico −16,6 dBFS) | **Silencio total** (−120 dBFS) |
| Retardo `CABLE Input` → `CABLE Output` | 58–82 ms | **32–38 ms** |
| Latencia estimada micrófono → `CABLE Input` | 22,6 ms | **20,9 ms**, sin cortes |

**Hipótesis confirmada para la captura por proceso:** en modo exclusivo la voz sigue llegando al micrófono virtual, pero la captura por proceso no la ve. Además el retardo del cable baja unos 25–45 ms, porque el buffer exclusivo es de 96 muestras (2 ms).

Datos para la Fase 1:

- **Formatos exclusivos que acepta `CABLE Input`** (48 kHz estéreo): PCM de 24 bits empaquetado (3 bytes) y PCM de 16 bits. Rechaza float de 32 bits y 24 bits en contenedor de 32. El motor debe convertir de `f32` a PCM de 24 bits al escribir.
- Período mínimo de 2 ms; no hizo falta realinear el tamaño del buffer.
- **La app pasa a ser dueña única de `CABLE Input`:** al abrirlo en exclusivo, cualquier otra app que estuviera reproduciendo ahí pierde su flujo (`AUDCLNT_E_DEVICE_INVALIDATED`), y las nuevas reciben `AUDCLNT_E_DEVICE_IN_USE`. Quien lee de `CABLE Output` (Discord) no se ve afectado. El motor debe manejar esos dos errores.
- Depende de que el ajuste de Windows "Permitir que las aplicaciones tomen el control exclusivo" esté activo en `CABLE Input` (lo está por defecto).

**Confirmado en Discord (2026-11-11):** el dueño repitió la prueba de la llamada con `--exclusive-render`, silenciado en Discord y compartiendo pantalla completa: **no se le oye por la transmisión**. Decisión: salida a `CABLE Input` en modo exclusivo (regla actualizada en `AGENTS.md`).

El dueño comparte siempre pantalla completa, así que compartir una ventana queda descartado como solución. Indica además que antes (con Wave Link) el eco también aparecía al compartir ventanas; no se ha vuelto a probar sin Wave Link.

### VB-Cable con *Max Latency* en `3x 512` (2026-11-11)

**Medido** con `cable-loop`, 8 clics por modo, tras cambiar el ajuste (sin reiniciar el equipo):

| Modo de render | Retardo medio |
|---|---|
| Compartido, normal | 90,9 ms |
| Compartido, bajo período | 60,8 ms |
| **Exclusivo** | **36,2 ms** |

El ajuste no produjo una mejora medible frente al valor por defecto. La mejora real viene del modo exclusivo. Total estimado hasta Discord: unos 21 ms + 36 ms ≈ **57 ms**.

**Sin verificar:**

- Si una captura de loopback **del dispositivo** `CABLE Input` (no por proceso) ve el flujo exclusivo.
- Las cifras de retardo del cable varían entre ejecuciones (el modo compartido dio entre 58 y 82 ms en la misma sesión).

La captura del K688 y el monitoreo siguen en modo compartido.

**Sin verificar además:**

- Si incluir un proceso raíz capta el audio de sus procesos hijos (navegadores).
- Capturas largas y deriva de reloj.

## Entorno

- **2026-11-11:** VB-Cable instalado (`CABLE Input`, `CABLE In 16ch` y `CABLE Output`, todos a 48 kHz) y Wave Link desinstalado: ya no hay endpoints de Elgato. Tarea 0.7 completa.

## CI

Workflow en `.github/workflows/ci.yml` (Windows, frontend + fmt + clippy + tests). **No verificado en GitHub**: se ejecutará con el primer push o pull request hacia `development`.
