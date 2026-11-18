# hid-monitor

Herramienta de investigación de la Fase 0 (tarea 0.2). Inspecciona las interfaces HID del micrófono Fifine K688 (`VID 0x3142`, `PID 0x0068`): lista las interfaces con su *report descriptor* en hexadecimal y muestra los *input reports* en tiempo real.

## Garantía de solo lectura

La herramienta **nunca envía nada al dispositivo**: no hay `write`, ni *output reports*, ni `send_feature_report` en ningún punto del código. Los dispositivos se abren de forma no exclusiva. La única consulta opcional es `get_feature_report` (una lectura), que solo se ejecuta con la opción experta `--read-feature <report_id>` y muestra una advertencia antes. Nunca se ejecuta por defecto.

## Uso

```powershell
# Listar interfaces y descriptores (comando por defecto)
cargo run -p fs-hid-monitor -- list

# Monitorizar todas las interfaces durante 5 segundos
cargo run -p fs-hid-monitor -- monitor --duration 5

# Solo la interfaz 3, omitiendo reportes repetidos, hasta Ctrl+C
cargo run -p fs-hid-monitor -- monitor --interface 3 --changes-only

# Otro dispositivo (VID/PID en hexadecimal)
cargo run -p fs-hid-monitor -- list --vid 3142 --pid 0068

# Ayuda
cargo run -p fs-hid-monitor -- --help
```

Salida de `monitor`: milisegundos desde el inicio, número de interfaz, *usage page*, longitud en bytes y payload en hexadecimal.

Si Windows mantiene alguna colección HID bloqueada, la herramienta lo indica y continúa con las demás interfaces.
