# Fase 0 — Mediciones y conclusiones

> Documento vivo. Cada sección indica qué está **medido**, qué es **hipótesis** y qué sigue **pendiente**.

## Estado de las tareas

| Tarea | Estado | Notas |
|---|---|---|
| 0.1 Descriptores USB | Parcial | Descriptores HID volcados. Faltan los descriptores UAC (`USBTreeView`). |
| 0.2 HID pasivo | Parcial | Herramienta lista. Falta mapear el mute táctil y las perillas tocándolos. |
| 0.3 Captura USB | Pendiente | Pista nueva: el chip es de MV-SILICON. |
| 0.4 Prototipo WASAPI | Parcial | Herramienta lista y períodos medidos. Falta la medición con audio real. |
| 0.5 Loopback por proceso | Pendiente | — |
| 0.6 Prueba de Discord | Pendiente | Requiere 0.7 y la medición de 0.4. |
| 0.7 VB-Cable | Pendiente | Lo instala el dueño. Wave Link sigue instalado. |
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
- Windows presenta el K688 como **2 canales**, no mono. El motor debe reducirlo a mono al capturar (hay que comprobar si ambos canales traen la misma señal).
- Todos los dispositivos están a 48 kHz: no hace falta conversión de frecuencia, solo compensar la deriva entre relojes.

**Presupuesto de latencia (estimación, falta medirla):** 10 ms de captura + 10 ms de reproducción + la cola intermedia + el buffer interno de VB-Cable. El mínimo teórico ronda los 20 ms sin contar VB-Cable ni efectos, así que la meta original de "menos de 20 ms de punta a punta" queda descartada con datos.

**Pendiente:** correr `run` con audio real (primero hacia los audífonos, después hacia `CABLE Input`) para obtener la latencia estimada, los cortes y la deriva entre relojes. El camino de `run` compila y tiene tests de su lógica, pero nunca se ejecutó con audio.

## HID (2026-11-10)

**Medido** con `cargo run -p fs-hid-monitor -- list`. Los descriptores completos están en `docs/protocol-k688.md`.

- Las dos interfaces HID (`MI_03` y `MI_04`) se abren sin problemas en modo no exclusivo.
- `MI_03` es un byte con 8 botones multimedia estándar. No tiene campos para las perillas.
- `MI_04` es un túnel opaco de 256 bytes de entrada y de salida, con un feature report de 8 bytes.
- En 5 segundos de escucha, sin tocar el micrófono, no llegó ningún reporte.
- El fabricante USB es `MV-SILICON`.

**Hipótesis:** el canal `MI_04` podría ser el protocolo de ajuste de DSP del fabricante del chip, no un canal de firmware. Hay que confirmarlo en la tarea 0.3 antes de sacar conclusiones. La regla de no escribir no cambia.

**Pendiente:** con `monitor` en marcha, tocar el mute y girar las dos perillas, y anotar qué reportes aparecen.

## Entorno

- VB-Cable **no está instalado** (no existe el endpoint `CABLE Input`).
- Wave Link **sigue instalado**: aparecen sus endpoints `Elgato Virtual Audio`, entre ellos uno de reproducción llamado `Microphone (fifine Microphone) (Elgato Virtual Audio)`. Al usar `latency-probe`, el filtro `--render` debe ser específico (por ejemplo, `Audifonos`).

## CI

Workflow en `.github/workflows/ci.yml` (Windows, frontend + fmt + clippy + tests). **No verificado en GitHub**: se ejecutará con el primer push o pull request hacia `development`.
