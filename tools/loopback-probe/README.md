# loopback-probe

Herramienta de investigación de la Fase 0 (tarea 0.5 del roadmap). Comprueba que la **captura
loopback por proceso** de Windows funciona desde Rust con el crate oficial `windows` 0.62,
como base para la futura función «Stream Safe» (capturar o excluir el audio de aplicaciones
concretas).

La herramienta **solo captura**: nunca reproduce audio y nunca cambia ajustes de dispositivos ni
de sesiones (no usa setters de volumen ni de silencio).

## Cómo funciona

1. `ActivateAudioInterfaceAsync` sobre el dispositivo virtual `VAD\Process_Loopback`
   (`VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK`), con un `PROPVARIANT` de tipo `VT_BLOB` que apunta a
   un `AUDIOCLIENT_ACTIVATION_PARAMS` (`AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK`, PID y modo
   `INCLUDE_TARGET_PROCESS_TREE` / `EXCLUDE_TARGET_PROCESS_TREE`).
2. El *completion handler* es un objeto COM ágil hecho con `#[implement]`; solo avisa por un
   canal y el hilo que espera llama a `GetActivateResult`.
3. `IAudioClient::Initialize` en modo compartido con `AUDCLNT_STREAMFLAGS_LOOPBACK` (más
   `AUDCLNT_STREAMFLAGS_EVENTCALLBACK` en modo por eventos), búfer de 20 ms y un formato elegido
   por la herramienta (este cliente no tiene formato de mezcla utilizable).
4. Un hilo de captura registrado en MMCSS «Pro Audio» vacía los paquetes sin reservar memoria,
   sin bloqueos y sin imprimir: copia a un búfer preasignado y publica estadísticas con atómicos.
   El hilo principal imprime los niveles cada segundo y escribe el WAV al terminar.

## Comandos

```text
loopback-probe [sessions] [--all]
loopback-probe capture (--pid <pid> | --name <texto>) --mode include|exclude
                       [--seconds <n>] [--wav <ruta>] [--format f32|i16]
                       [--rate <hz>] [--poll]
loopback-probe --help
```

- `sessions` (comando por defecto): lista los procesos con sesiones de audio en el endpoint de
  reproducción por defecto (PID, ejecutable, estado y pico actual). `--all` añade el resto de
  endpoints de reproducción activos.
- `capture`: captura el audio del árbol de procesos indicado (`include`) o de todo excepto ese
  árbol (`exclude`).
  - `--name` es una alternativa a `--pid`: subcadena del nombre del ejecutable (sin distinguir
    mayúsculas) resuelta con la lista de sesiones de todos los endpoints; da error si no
    coincide ningún PID o si coinciden varios.
  - `--seconds` de 1 a 600 (por defecto 5). `--wav` escribe un WAV float de 32 bits **después**
    de la captura. `--format` `f32` (por defecto) o `i16`; `--rate` de 8000 a 192000 Hz (por
    defecto 48000); siempre estéreo. `--poll` usa sondeo con temporizador en lugar de eventos.

## Ejemplos

```powershell
# Ver qué procesos están sonando
cargo run -p fs-loopback-probe -- sessions --all

# Capturar solo Discord durante 10 s y guardarlo para escucharlo
cargo run -p fs-loopback-probe -- capture --name discord --mode include --seconds 10 --wav tools\captures\discord.wav

# Capturar todo menos un PID concreto, en 16 bits a 44,1 kHz y con sondeo
cargo run -p fs-loopback-probe -- capture --pid 1234 --mode exclude --format i16 --rate 44100 --poll
```

La salida por segundo muestra frames, paquetes, pico y RMS en dBFS. El resumen final incluye
frames totales, frecuencia efectiva observada, pico y RMS globales, si hubo audio no silencioso
(pico > -60 dBFS), tamaños de paquete, latencia de lectura (marca QPC del paquete hasta el
retorno de `GetBuffer`), despertares, *flags* de paquete y huecos de posición y de marca de
tiempo.

## Resultados y limitaciones descubiertas (Windows 11 26100)

- **Funciona**: `include` captura solo el árbol del proceso y `exclude` todo lo demás. Con dos
  capturas simultáneas, «include Chrome» y «exclude fuente de prueba» dieron niveles idénticos
  segundo a segundo, y «exclude Chrome» coincidió con «include fuente de prueba».
- **Formatos**: funcionan 48 kHz estéreo float de 32 bits y 44,1 kHz estéreo PCM de 16 bits,
  ambos con un `WAVEFORMATEX` simple (`cbSize = 0`) y sin `AUTOCONVERTPCM`.
- **Modo por eventos**: funciona (`LOOPBACK | EVENTCALLBACK`, flags `0x00060000`), un evento por
  paquete y ningún *timeout*. El sondeo también funciona.
- **Paquetes**: siempre de 10 ms (480 frames a 48 kHz, 441 a 44,1 kHz). `GetBufferSize` devuelve
  10 ms aunque se pidan 20 ms. La latencia de lectura es de unos 9-12 ms en modo por eventos.
- **No implementados**: `GetDevicePeriod` y `GetStreamLatency` devuelven `E_NOTIMPL`
  (0x80004001). `GetMixFormat` no sirve: el formato lo elige la aplicación.
- **Silencio**: si el proceso no reproduce nada, el stream sigue entregando paquetes continuos
  con ceros (sin el flag `AUDCLNT_BUFFERFLAGS_SILENT`).
- **PID inexistente**: la activación **no falla**; simplemente se captura silencio. La futura
  implementación debe validar el PID por su cuenta.
- **Huecos al arrancar o parar streams del proceso**: con una fuente que abre y cierra un stream
  por sonido, faltan unos 20 ms de tiempo real por cada arranque (huecos en las marcas QPC), sin
  huecos en la posición del dispositivo ni flag de discontinuidad. Hay que usar las marcas QPC
  para detectar y rellenar esos huecos si se necesita un reloj continuo.
- **Trampa del crate `windows`**: `PROPVARIANT` implementa `Drop` con `PropVariantClear`, que
  liberaría con `CoTaskMemFree` el puntero del blob prestado y corrompería el heap. Hay que
  envolverlo en `ManuallyDrop` (lo detectó un test unitario).
- **`#[implement]`** necesita `windows-core` como dependencia directa (la macro genera rutas
  `::windows_core`).
- **Sin verificar**: si el stream depende del endpoint al que reproduce el proceso (no se
  cambió el dispositivo por defecto ni se reprodujo en otro endpoint, para no modificar ajustes
  ni reproducir audio). Tampoco se probaron aplicaciones multiproceso como navegadores con
  varios procesos de audio, más canales que estéreo ni capturas largas.
