# Protocolo USB del Fifine K688

> Documento vivo. Se completa durante la Fase 0 y la Fase 7. **No escribir al dispositivo nada que no esté documentado aquí.**

## Identificación (verificado 2026-11-04)
| Campo | Valor |
|---|---|
| VID / PID | `0x3142` / `0x0068` |
| Producto USB | `fifine Microphone` |
| Fabricante USB | `MV-SILICON` (verificado 2026-11-10 con `tools/hid-monitor`) |
| Serial | `20190808` |
| Driver | Genérico de Windows (`usb.inf`, `wdma_usb.inf`, `input.inf`) |
| Nombre del dispositivo compuesto | `Shenzhen Xunweijia MV-SILICON fifine Microphone USB Composite Device` (USBTreeView, 2026-11-11) |
| Versión UAC | **USB Audio Class 1.0** (`bcdADC = 0x0100`); driver `usbaudio.sys` 10.0.26100.9457 (verificado 2026-11-11) |
| Vendor ID | `0x3142` = Shenzhen Xunweijia Technology Development Co., Ltd |
| Firmware (`bcdDevice`) | `REV_0100` (1.00), según el Hardware ID `USB\VID_3142&PID_0068&REV_0100&MI_00` |
| Puerto | USB 3.0, controlador AMD xHCI, puerto 4 |
| Conexión en uso | USB-C directo al PC. Jack de audífonos del micrófono sin uso. |

## Reglas de seguridad
1. Solo lectura por defecto: reportes de entrada y `GetFeature`.
2. Ninguna escritura (`SetFeature`, reportes de salida) que no esté documentada en este archivo con su origen (captura de software oficial).
3. Nunca probar comandos al azar ni por fuerza bruta en `MI_04`: por el tamaño de sus reportes podría ser un canal de actualización de firmware (hipótesis sin confirmar).

## Interfaces
| MI | Clase | Detalle |
|---|---|---|
| `MI_00` | USB Audio Class (control) | Captura 24-bit / 48 kHz; reproducción estéreo 24-bit / 48 kHz (jack de audífonos). Windows expone la captura en modo compartido como 2 canales, float 32, 48 kHz (medido 2026-11-10), pero el dispositivo es mono (ver "Formatos de audio"). |
| `MI_01` | USB Audio Streaming | Reproducción hacia el jack (verificado 2026-11-11; ver "Interfaces y endpoints") |
| `MI_02` | USB Audio Streaming | Captura del micrófono (verificado 2026-11-11) |
| `MI_03` | HID Consumer Control | `UsagePage 0x000C`, `Usage 0x0001`, Input 2 bytes |
| `MI_04` | HID Vendor-defined | `UsagePage 0xFF00`, `Usage 0x55AA`, Input 257 / Output 257 / Feature 9 bytes |

## Formatos de audio (USBTreeView, 2026-11-11)

| Dirección | Canales | Frecuencias | Profundidad |
|---|---|---|---|
| Captura (micrófono) | **1 (mono)** | 44 100 y 48 000 Hz | 16 y 24 bits |
| Reproducción (jack) | 2 (estéreo) | 44 100 y 48 000 Hz | 16 y 24 bits |

- El micrófono es **mono**. Los 2 canales que entrega WASAPI en modo compartido son el mismo canal duplicado por el motor de audio de Windows: el motor de la app puede quedarse con uno solo.
- El filtro de audio tiene 4 pines: flujo de reproducción, flujo de captura (`Capture`), salida analógica (`Speakers`, el jack) y entrada analógica (`Microphone`).
- El endpoint de captura anuncia solo formatos de 16 bits (44,1 y 48 kHz, mono) en su lista de formatos compatibles, aunque el dispositivo admite 24 bits. Falta comprobar qué formato está configurado en el panel de Sonido.

## Topología UAC

Verificado el 2026-11-11 con el volcado del nodo compuesto en USBTreeView. `bcdADC = 0x0100` (USB Audio Class 1.0), `bcdUSB = 0x0110` (USB 1.1, Full-Speed, 12 Mbit/s), 100 mA, 5 interfaces.

```mermaid
flowchart LR
    IT4["IT 4: Micrófono (1 canal)"] --> FU5["FU 5: mute + volumen"]
    FU5 --> OT7["OT 7: USB hacia el PC (captura)"]
    IT4 --> FU8["FU 8: mute + volumen"]
    FU8 --> MU6["Mixer 6"]
    IT1["IT 1: USB desde el PC (2 canales)"] --> MU6
    MU6 --> FU2["FU 2: mute + volumen L/R"]
    FU2 --> OT3["OT 3: Jack de audífonos"]
```

| Unidad | Qué controla | Cómo se ve en Windows |
|---|---|---|
| Feature Unit 5 | Mute y volumen de la **captura** | Nivel del dispositivo de grabación (`IAudioEndpointVolume` de captura) |
| Feature Unit 8 | Mute y volumen del **monitoreo directo** (micrófono → jack) | Control "Micrófono" en la pestaña Niveles del dispositivo de reproducción |
| Mixer Unit 6 | Mezcla el micrófono (vía FU 8) con el audio del PC | — |
| Feature Unit 2 | Mute y volumen general del jack (L y R) | Nivel del dispositivo de reproducción |

Conclusiones:

- **Existe monitoreo directo por hardware** (micrófono → jack) y se controla con una Feature Unit estándar. No hace falta el canal vendor para esto. Hoy no se usa: no hay audífonos en el jack.
- La captura tiene mute y volumen estándar (FU 5): es lo que maneja `IAudioEndpointVolume`.
- No hay controles de ganancia automática, graves, agudos ni ecualizador en ninguna unidad.

### Interfaces y endpoints

| Interfaz | Función | Endpoint | Formatos |
|---|---|---|---|
| 0 | Audio Control | Solo control | — |
| 1 | Audio Streaming, reproducción | `0x02` OUT, isócrono adaptativo | 2 canales, 16 o 24 bits, 44,1 / 48 kHz |
| 2 | Audio Streaming, captura | `0x82` IN, isócrono adaptativo | 1 canal, 16 o 24 bits, 44,1 / 48 kHz |
| 3 | HID Consumer Control | `0x81` IN, interrupción, 64 bytes, 1 ms | — |
| 4 | HID Vendor | **Ninguno** (solo control) | — |

La interfaz 4 no tiene endpoint de interrupción: el dispositivo **no puede enviar nada por su cuenta** en el canal vendor. Solo responde a peticiones de control (`GET_REPORT` / `SET_REPORT`). Eso explica que la escucha pasiva no reciba nada, y confirma que es un canal de petición y respuesta para una herramienta de PC.

## Controles UAC (Feature Units)
Rango observado en la captura (FU 5): volumen al 95 % = 14,72 dB.

Medido con `IAudioEndpointVolume::GetVolumeRange` sobre el endpoint de captura del K688 (`cargo run -p fs-mic-device --example probe_volume`, solo lectura): **mínimo 0,00 dB, máximo +16,00 dB, paso 0,0039 dB (1/256 dB)**; con el volumen de Windows al 100 % el nivel leído fue 16,00 dB. _Pendiente: rangos en dB de las demás Feature Units (FU 8 monitoreo, FU 2 jack)._

## Mute táctil

Verificado el 2026-11-11 con `latency-probe mute-watch` mientras el dueño tocaba el botón (4 ciclos de mute).

| Señal | ¿Cambia? | Notas |
|---|---|---|
| Reporte HID en `MI_03` | No | — |
| Estado de mute UAC (`IAudioEndpointVolume`) | No | Siguió en "mute off" y volumen 95 % durante toda la prueba |
| Captura en silencio digital (muestras en cero) | **Sí** | Todas las muestras pasan a 0,0 exacto mientras está silenciado |

**El mute táctil lo aplica el firmware poniendo la señal en cero**, sin avisar al PC. La única forma de detectarlo es el silencio digital en la captura. Es fiable: con el micrófono activo el ruido de fondo nunca es cero exacto (picos mínimos observados de 0,000003). La detección tarda lo que dure la ventana de análisis (100 ms en la prueba).

Consecuencia: la app puede **reflejar** el mute físico, pero no puede activarlo ni apagarlo, ni encender el LED por las vías estándar.

## HID Consumer Control (MI_03)

Report descriptor (33 bytes, verificado 2026-11-10 con `cargo run -p fs-hid-monitor -- list`):
```
05 0c 09 01 a1 01 09 e9 09 ea 09 b5 09 b6 09 e2
09 b3 09 cd 09 b7 15 00 25 01 75 01 95 08 81 42
c0
```

Un solo reporte de entrada de **1 byte**, sin Report ID (Windows antepone un byte `00`, de ahí los 2 bytes). Cada bit es un botón de Consumer Control:

| Bit | Usage | Significado estándar |
|---|---|---|
| 0 | `0xE9` | Subir volumen |
| 1 | `0xEA` | Bajar volumen |
| 2 | `0xB5` | Pista siguiente |
| 3 | `0xB6` | Pista anterior |
| 4 | `0xE2` | Mute |
| 5 | `0xB3` | Avance rápido |
| 6 | `0xCD` | Reproducir / pausar |
| 7 | `0xB7` | Detener |

Son teclas multimedia que Windows interpreta por su cuenta (volumen y mute **del sistema**, no del micrófono). No hay ningún campo para la posición de las perillas. El descriptor parece genérico del chip: falta comprobar qué bits usa de verdad el K688.

**Verificado 2026-11-11:** con `monitor` en marcha durante 30 s, tocar el mute y girar las dos perillas **no produce ningún reporte** en `MI_03` ni en `MI_04`. El K688 no usa estos botones.

| Acción física | Reporte (hex) | Notas |
|---|---|---|
| — | — | — |

## HID Vendor (MI_04)

Report descriptor (50 bytes, verificado 2026-11-10):
```
06 00 ff 0a aa 55 a1 01 09 01 15 00 26 ff 00 75
08 96 00 01 81 02 09 01 15 00 26 ff 00 75 08 96
00 01 91 02 09 01 15 00 26 ff 00 75 08 95 08 b1
02 c0
```

| Reporte | Tamaño | Notas |
|---|---|---|
| Input | 256 bytes | Sin Report ID; bytes opacos (0–255) |
| Output | 256 bytes | Sin Report ID. **No escribir.** |
| Feature | 8 bytes | Sin Report ID. Aún no leído. |

El descriptor no describe ningún campo: es un túnel de bytes sin estructura. En 5 segundos de escucha pasiva, sin tocar el micrófono, no emitió ningún reporte de entrada.

**Hipótesis (sin confirmar):** el fabricante USB es `MV-SILICON` (Shanghai Mountain View Silicon), que fabrica SoC de audio con DSP. Ese fabricante tiene una herramienta de PC para ajustar los efectos del chip por USB HID (ACPWorkbench). Si este canal es ese protocolo, serviría para configurar el DSP interno más que para actualizar firmware, y podría existir documentación o un SDK de referencia. Es una pista para la tarea 0.3, no un permiso para escribir.

_Pendiente: leer el feature report (solo lectura, con `--read-feature 0`) cuando el dueño lo autorice._

**Software oficial de referencia:** _pendiente (0.3): anotar si existe alguna utilidad de Fifine para el K688. Si no existe, este canal queda en solo lectura de forma definitiva._

| Dirección | Report ID | Payload | Significado | Verificado |
|---|---|---|---|---|
| — | — | — | — | — |
