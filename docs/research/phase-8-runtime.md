# Fase 8.1 — Runtime de IA (ONNX Runtime + DirectML)

> **Descartado (2026-11-19).** Al descartar la voz IA (8.3–8.5) ya no hay consumidor para ONNX Runtime: añadía ~23 MB al ejecutable, `DirectML.dll` (18,5 MB) y la dependencia del runtime de Visual C++. El crate `crates/voice-ai` (rama `feature/voice-ai-runtime`) no se fusionó; este informe documenta lo medido por si se retoma. DeepFilterNet (8.2) corre en CPU con `tract` y no depende de él.

> Documento vivo. Cada sección indica qué está **medido**, qué es **hipótesis** y qué sigue **pendiente**.

## Resumen

- Crate nuevo `crates/voice-ai` (`fs-voice-ai`): arranque de ONNX Runtime, descubrimiento de GPU por DXGI, selección de proveedor DirectML → CPU con el motivo registrado, creación de sesiones con optimización de grafo y timeout, y un worker de inferencia genérico alimentado por anillos SPSC sin bloqueo.
- Dependencia `ort = "=2.0.0-rc.15"` en `[workspace.dependencies]` (ONNX Runtime **1.31.0**). No existe todavía un `ort` 2.x estable; rc.15 es la última publicada (2026-11-19). Se fija con `=` porque los rc rompen API entre versiones.
- Features: `std`, `directml`, `download-binaries`, `copy-dylibs`, `tls-native`, `api-31` (sin `ndarray` ni `tracing`).

## Cómo se enlaza (medido)

`download-binaries` con `directml` en `x86_64-pc-windows-msvc` descarga de la CDN de pyke `x86_64-pc-windows-msvc+directml.tar.lzma2` y lo deja en `%LOCALAPPDATA%\ort.pyke.io\dfbin\x86_64-pc-windows-msvc\<hash>\`:

| Archivo | Tamaño | Uso |
|---|---|---|
| `onnxruntime.lib` | 359 948 106 B (343 MiB) | **Enlace estático**: ONNX Runtime queda dentro del exe. No hay `onnxruntime.dll`. |
| `DirectML.dll` | 18 527 776 B (17,7 MiB) | Redistribuible DirectML **1.15.4**. Única DLL de runtime. |

- `copy-dylibs` crea un enlace simbólico (con el modo desarrollador de Windows activo; si no, copia) de `DirectML.dll` en `target/debug/` y `target/release/`. Por eso `cargo build -p koda-fx` y `npm run tauri dev` la encuentran junto al exe sin pasos extra.
- Los binarios de test de Rust 1.100 viven en `target/debug/build/<crate>/<hash>/out/`, donde no hay copia: allí el cargador usa `C:\Windows\System32\DirectML.dll`. En este PC es la **1.15.6** del sistema (10 239 288 B), más nueva que la redistribuible, y funciona.
- `ort-sys` añade `dxguid`, `DXCORE`, `DXGI`, `D3D12` y `DirectML` al enlazado. El exe importa de forma directa `d3d12.dll`, `dxgi.dll`, `MSVCP140.dll` y `MSVCP140_1.dll` (C++ STL de ONNX Runtime). Rust enlaza `vcruntime` estático, así que `MSVCP140*.dll` son dependencias **nuevas** de la app.
- `app/src-tauri/build.rs` enlaza `DirectML.dll` con `/DELAYLOAD` (+ `delayimp.lib`). **Medido** con `pefile`: `directml.dll` aparece en la tabla de importación diferida del exe. Así la app arranca aunque falte la DLL; `AiRuntime::bootstrap` la busca con `LoadLibraryW`, informa su ruta y, si falla, elige CPU con `FallbackReason::DirectMlLibraryMissing`.

## Tamaño del exe (medido)

| Build | Sin `fs-voice-ai` (development `6426395`) | Con `fs-voice-ai` |
|---|---|---|
| `koda-fx.exe` debug | 27 270 656 B (26,0 MiB) | 54 065 664 B (51,6 MiB) |
| `koda-fx.exe` release (LTO) | 9 430 528 B (9,0 MiB) | 32 069 120 B (30,6 MiB) |

ONNX Runtime estático suma **~22,6 MB** al exe release; con `DirectML.dll` la app crece ~40 MB en total.

## DirectML en la RX 9060 XT (medido, 2026-11-19)

`cargo test -p fs-voice-ai -- --ignored --nocapture`:

```text
ONNX Runtime 1.31.0 | DirectMl { device_id: 0 } | fallback None | Some("C:\\WINDOWS\\SYSTEM32\\DirectML.dll")
  adapter 0 luid=0xc008 "AMD Radeon RX 9060 XT" Amd 16191 MiB discrete=true
  adapter 1 luid=0x1a186 "AMD Radeon RX 9060 XT" Amd 16191 MiB discrete=true
  adapter 2 luid=0xfb69 "Microsoft Basic Render Driver" Microsoft 0 MiB discrete=false
  149.1 µs per run
```

- DXGI lista la RX 9060 XT **dos veces** con LUID distintos (dos adaptadores lógicos de la misma GPU). La selección toma la de más VRAM y, a igualdad, el índice menor (0). DirectML acepta el índice 0.
- El modelo de prueba es `y = x + x` sobre `float[1, 480]`, serializado a mano en `src/test_model.rs` (se usa `Add` y no `Identity` para que ONNX Runtime no elimine el nodo y corra un kernel en DirectML). 149–158 µs por ejecución incluye la copia CPU→GPU→CPU: es el piso de latencia por bloque para modelos pequeños.
- Sesiones DirectML: `with_parallel_execution(false)` y `with_memory_pattern(false)` (requisito de DirectML), `error_on_failure()` para detectar el fallo y reintentar en CPU registrando `DirectMlRegistrationFailed`.

## Worker de inferencia

- El hilo de audio solo usa `AudioSide::push`/`pop`: copias a anillos `rtrb` preasignados y contadores atómicos. Sin asignaciones, bloqueos ni logs.
- El hilo `voice-ai-worker` arma una ventana de `block_len` muestras (solapamiento `block_len - hop_len`) y pide `hop_len` muestras al modelo (`BlockModel`).
- Degradación: si esperan más de `max_backlog_hops` saltos, procesa solo el más nuevo; los saltados entran en la ventana (contexto continuo) y emiten silencio o la señal seca (`SkipFill`). Todo se cuenta en `WorkerStats` (bloques, saltos, errores, descartes, underruns, último/máximo/medio por bloque y factor de tiempo real).

## Lo que necesitará el instalador NSIS (9.6)

| Archivo | Tamaño | Notas |
|---|---|---|
| `koda-fx.exe` | 32 069 120 B | ONNX Runtime va dentro (estático). |
| `DirectML.dll` 1.15.4 | 18 527 776 B | Junto al exe. Copiarla de `target/release/DirectML.dll` (Tauri `bundle.resources` o paso propio de NSIS). Licencia: redistribuible de Microsoft (paquete NuGet `Microsoft.AI.DirectML`). |
| VC++ 2015-2022 x64 (`MSVCP140.dll`, `MSVCP140_1.dll`) | ~0,6 MB app-local o redistribuible de ~25 MB | Nueva dependencia por ONNX Runtime. Opciones: instalar `vc_redist.x64.exe` o copiar las dos DLL junto al exe. |
| Modelos `.onnx` | — | No van en el repo (`models/` y `*.onnx` ignorados); se descargan o copian aparte. |

**Hipótesis:** dejar `DirectML.dll` junto al exe hace que gane sobre la del sistema (orden de búsqueda de Windows). En Windows 11 24H2 la del sistema (1.15.6) es más nueva; si en 9.6 se prefiere la del sistema basta con no incluirla, porque la carga diferida + sondeo ya cubre su ausencia.

## Pendiente

- Medir el tiempo por bloque con modelos reales (DeepFilterNet 3 en 8.2, RVC en 0.8/8.3).
- Prioridad del hilo del worker (MMCSS "Pro Audio" o similar) si los modelos reales muestran jitter.
