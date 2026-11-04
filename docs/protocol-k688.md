# Protocolo USB del Fifine K688

> Documento vivo. Se completa durante la Fase 0 y la Fase 7. **No escribir al dispositivo nada que no esté documentado aquí.**

## Identificación (verificado 2026-11-04)
| Campo | Valor |
|---|---|
| VID / PID | `0x3142` / `0x0068` |
| Producto USB | `fifine Microphone` |
| Serial | `20190808` |
| Driver | Genérico de Windows (`usb.inf`, `wdma_usb.inf`, `input.inf`) |

## Interfaces
| MI | Clase | Detalle |
|---|---|---|
| `MI_00` | USB Audio Class | Captura mono 24-bit / 48 kHz; reproducción estéreo 24-bit / 48 kHz (jack de audífonos) |
| `MI_03` | HID Consumer Control | `UsagePage 0x000C`, `Usage 0x0001`, Input 2 bytes |
| `MI_04` | HID Vendor-defined | `UsagePage 0xFF00`, `Usage 0x55AA`, Input 257 / Output 257 / Feature 9 bytes |

## Controles UAC (Feature Units)
_Pendiente (Fase 0): volumen y mute de captura y reproducción, y sus rangos en dB._

## HID Consumer Control (MI_03)
_Pendiente: mapear qué reportes envían el mute táctil y las perillas._

| Acción física | Reporte (hex) | Notas |
|---|---|---|
| — | — | — |

## HID Vendor (MI_04)
_Pendiente: volcar el report descriptor y leer el feature report (solo lectura)._

| Dirección | Report ID | Payload | Significado | Verificado |
|---|---|---|---|---|
| — | — | — | — | — |
