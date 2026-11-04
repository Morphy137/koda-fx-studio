# ADR 0001 — Stack: Rust + Tauri 2 + SvelteKit

- **Estado:** Aceptada (2026-11-04)
- **Contexto:** Se evaluó Go + Wails como alternativa más liviana en disco y más rápida de compilar. La regla del dueño fue: "Go si no nos limita en nada a futuro; si no, Rust".

## Evaluación
Go **sí** limitaría funciones futuras:
1. **Host de plugins VST3/CLAP:** VST3 es una API C++ (con interfaces tipo COM). Desde Go requiere una capa C++ adicional vía `cgo`. En Rust existen bindings (`vst3`, `clack`).
2. **Tiempo real estricto:** el recolector de memoria y el planificador de goroutines de Go no ofrecen garantías en el callback de audio. Rust no tiene recolector de memoria.
3. **Ecosistema de audio e IA:** `windows` (WASAPI/COM oficial de Microsoft), `ort` (ONNX Runtime con DirectML), `nnnoiseless` (RNNoise en Rust puro), `hidapi`, `rubato`. En Go, casi todo pasa por `cgo` + MinGW.
4. **SIMD / rendimiento DSP:** mejor soporte en Rust.

## Decisión
Rust (motor) + Tauri 2 (contenedor) + SvelteKit 5 / TypeScript (UI).

## Consecuencias
- Mayor uso de disco y compilaciones más lentas. Mitigación: `profile.dev` con `debug = "line-tables-only"`, dependencias sin debug info y un solo `target/` compartido por todo el workspace. `cargo clean` cuando haga falta.
- Rust y MSVC Build Tools ya estaban instalados: no hubo que agregar herramientas.
