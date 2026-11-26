# tools/

Binarios Rust que no forman parte de la aplicación en ejecución. Todos son miembros del workspace.

| Carpeta | Paquete | Qué es | ¿Se distribuye? |
| --- | --- | --- | --- |
| [`setup/`](setup) | `koda-fx-setup` | **Koda FX Setup**, el asistente que instala, actualiza y desinstala la app. Se compila con `scripts/build-setup.ps1` (perfil `release-setup`); ver [`docs/installer.md`](../docs/installer.md). | Sí |
| [`hid-monitor/`](hid-monitor/README.md) | `fs-hid-monitor` | Inspección de solo lectura de las interfaces HID del Fifine K688. | No |
| [`latency-probe/`](latency-probe/README.md) | `fs-latency-probe` | Mediciones de latencia de WASAPI, botón de silencio, retardo de VB-Cable y formatos en modo exclusivo. | No |
| [`loopback-probe/`](loopback-probe/README.md) | `fs-loopback-probe` | Captura loopback por proceso, base de Stream Safe y de la referencia del cancelador de eco. | No |

## Compilación

Las tres herramientas de investigación quedan fuera de `default-members`: un `cargo build` o `cargo test` sin argumentos no las incluye. Se usan con `-p`:

```powershell
cargo run -p fs-latency-probe -- devices
```

CI las analiza y prueba junto con el resto mediante `cargo clippy --workspace` y `cargo test --workspace`.

## Reglas

- Las herramientas deben ser **de solo lectura** sobre el dispositivo, salvo que una acción esté documentada y marcada explícitamente (ver el README de cada una y [`docs/protocol-k688.md`](../docs/protocol-k688.md)).
- Las capturas crudas (`*.pcapng`, `*.wav`) van en `tools/captures/`; Git ignora esa carpeta y cualquier `.wav` bajo `tools/`, porque pueden contener voz o datos del equipo. Los hallazgos se resumen en `docs/`.
