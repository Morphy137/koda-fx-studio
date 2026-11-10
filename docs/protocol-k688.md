# Protocolo USB del Fifine K688

> Documento vivo. Se completa durante la Fase 0 y la Fase 7. **No escribir al dispositivo nada que no esté documentado aquí.**

## Identificación (verificado 2026-11-04)
| Campo | Valor |
|---|---|
| VID / PID | `0x3142` / `0x0068` |
| Producto USB | `fifine Microphone` |
| Serial | `20190808` |
| Driver | Genérico de Windows (`usb.inf`, `wdma_usb.inf`, `input.inf`) |
| Versión UAC | _Pendiente (0.1)._ `wdma_usb.inf` sugiere USB Audio Class 1; confirmar con `bcdADC`. |
| Firmware (`bcdDevice`) | _Pendiente (0.1)._ |
| Conexión en uso | USB-C directo al PC. Jack de audífonos del micrófono sin uso. |

## Reglas de seguridad
1. Solo lectura por defecto: reportes de entrada y `GetFeature`.
2. Ninguna escritura (`SetFeature`, reportes de salida) que no esté documentada en este archivo con su origen (captura de software oficial).
3. Nunca probar comandos al azar ni por fuerza bruta en `MI_04`: por el tamaño de sus reportes podría ser un canal de actualización de firmware (hipótesis sin confirmar).

## Interfaces
| MI | Clase | Detalle |
|---|---|---|
| `MI_00` | USB Audio Class (control) | Captura mono 24-bit / 48 kHz; reproducción estéreo 24-bit / 48 kHz (jack de audífonos) |
| `MI_01`, `MI_02` | _Pendiente (0.1)_ | Presumiblemente las interfaces de streaming de audio (captura y reproducción); confirmar con el volcado de descriptores |
| `MI_03` | HID Consumer Control | `UsagePage 0x000C`, `Usage 0x0001`, Input 2 bytes |
| `MI_04` | HID Vendor-defined | `UsagePage 0xFF00`, `Usage 0x55AA`, Input 257 / Output 257 / Feature 9 bytes |

## Topología UAC
_Pendiente (0.1): terminales de entrada y salida, Feature Units y Mixer Units, y cómo se conectan. Anotar si existe una ruta micrófono → jack (monitoreo directo por hardware) y si tiene control de volumen o mute._

## Controles UAC (Feature Units)
_Pendiente (Fase 0): volumen y mute de captura y reproducción, y sus rangos en dB._

## Mute táctil
_Pendiente (0.2): qué cambia al tocarlo._

| Señal | ¿Cambia? | Notas |
|---|---|---|
| Reporte HID en `MI_03` | — | — |
| Estado de mute UAC (`IAudioEndpointVolume`) | — | — |
| Captura en silencio digital (muestras en cero) | — | — |

## HID Consumer Control (MI_03)
_Pendiente: mapear qué reportes envían el mute táctil y las perillas._

| Acción física | Reporte (hex) | Notas |
|---|---|---|
| — | — | — |

## HID Vendor (MI_04)
_Pendiente: volcar el report descriptor y leer el feature report (solo lectura)._

**Software oficial de referencia:** _pendiente (0.3): anotar si existe alguna utilidad de Fifine para el K688. Si no existe, este canal queda en solo lectura de forma definitiva._

| Dirección | Report ID | Payload | Significado | Verificado |
|---|---|---|---|---|
| — | — | — | — | — |
