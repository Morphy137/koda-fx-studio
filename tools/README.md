# tools/

Scripts de diagnóstico e ingeniería inversa (Fase 0 y Fase 7).

- Las capturas crudas (`*.pcapng`) van en `tools/captures/`, que está ignorado por Git. Los hallazgos se resumen en `docs/protocol-k688.md`.
- Las herramientas en Rust (`hid-monitor`, `latency-probe`, `loopback-probe`) son crates binarios: al crearlas, se agregan a `members` en el `Cargo.toml` raíz.
- Los scripts deben ser **de solo lectura** sobre el dispositivo, salvo que estén documentados y marcados explícitamente.
