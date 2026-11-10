# latency-probe

Prototipo de investigación de la Fase 0 (tarea 0.4). Mide qué latencia puede entregar realmente **WASAPI en modo compartido** con el hardware de esta máquina (Fifine K688 + dispositivo de salida), para fijar un presupuesto de latencia realista. Además incluye dos comandos de investigación: `mute-watch` (cómo se ve en el PC el botón táctil de silencio del micrófono) y `cable-loop` (retardo interno de un cable virtual).

- Solo modo compartido, orientado a eventos. **Nunca abre un dispositivo en modo exclusivo**, así que el micrófono sigue disponible para otras aplicaciones.
- Los hilos de audio no reservan memoria, no usan locks, no imprimen y se registran en MMCSS como "Pro Audio". Las estadísticas se publican con atómicos (o colas SPSC preasignadas) y solo imprime el hilo principal.
- **Nunca cambia ningún ajuste del dispositivo**: no hay `SetMute`, `SetMasterVolume*` ni cambios de dispositivo predeterminado.

## Advertencia

> **`run` reproduce el micrófono en la salida elegida.** Usa auriculares o VB-Cable (`CABLE Input`) como salida. **Nunca altavoces**: provocarías realimentación (acople) y un pitido fuerte.

`cable-loop` reproduce clics, y por seguridad **se niega a ejecutarse** si el nombre del dispositivo de salida no contiene `CABLE` (salvo que se pase `--allow-any-render`).

`devices` y `mute-watch` son de solo lectura y no emiten ningún sonido.

## Uso

Desde la raíz del repositorio:

```powershell
# Listar dispositivos activos y sus periodos (comando por defecto)
cargo run -p fs-latency-probe -- devices

# 10 s con el periodo por defecto (10 ms), micrófono -> auriculares
cargo run -p fs-latency-probe -- run --capture "fifine" --render "Audifonos"

# 30 s pidiendo el periodo mínimo del motor (IAudioClient3)
cargo run -p fs-latency-probe -- run --capture "fifine" --render "CABLE Input" --seconds 30 --low-latency

# Ver cómo aparece el botón táctil de silencio (tócalo mientras corre)
cargo run -p fs-latency-probe -- mute-watch --capture "fifine" --seconds 30

# Retardo interno de VB-Cable (inaudible: todo queda dentro del cable)
cargo run -p fs-latency-probe -- cable-loop --render "CABLE Input" --capture "CABLE Output"
cargo run -p fs-latency-probe -- cable-loop --render "CABLE Input" --capture "CABLE Output" --low-latency
```

Opciones de `run`:

| Opción | Significado |
| --- | --- |
| `--capture <texto>` | Subcadena (sin distinguir mayúsculas) del nombre del micrófono. Obligatoria. |
| `--render <texto>` | Subcadena del nombre del dispositivo de salida. Obligatoria. |
| `--seconds <n>` | Duración, de 1 a 3600 (por defecto 10). |
| `--low-latency` | Inicializa con `IAudioClient3::InitializeSharedAudioStream` y el periodo mínimo del motor. Sin esta opción usa `Initialize` con el periodo por defecto. |
| `--render-periods <n>` | Periodos del dispositivo de salida que el bucle de render mantiene en cola (entero ≥ 1, por defecto 1). El render ya no rellena todo el buffer del dispositivo: en cada evento escribe solo `objetivo − padding actual` tramas, con objetivo = `n × periodo` (acotado al tamaño del buffer). El prerrelleno de silencio inicial usa el mismo objetivo. |

Si el texto no coincide con ningún dispositivo, o coincide con varios, el programa termina con un error que lista los nombres disponibles. Un nombre idéntico al texto (sin distinguir mayúsculas) gana a los que solo lo contienen.

## Cómo leer la salida de `devices`

Por cada dispositivo activo se muestra:

- **mix format**: formato del motor de audio de Windows en modo compartido (frecuencia, canales, bits, float/PCM). Puede mostrar 2 canales aunque el micrófono sea mono.
- **device period**: `GetDevicePeriod`, periodo por defecto y mínimo en ms.
- **engine period**: `IAudioClient3::GetSharedModeEnginePeriod`, en tramas y ms: por defecto, fundamental (paso entre periodos válidos), mínimo y máximo.
- **below 10 ms**: veredicto clave. `YES` significa que el controlador permite periodos de modo compartido por debajo de 10 ms; `NO` significa que el mínimo es 10 ms y `--low-latency` no aportará nada.

Si `IAudioClient3` no está disponible en un dispositivo, se indica en lugar de fallar. Al final hay una tabla resumen con todos los dispositivos.

## Cómo leer la salida de `run`

Primero se imprime la configuración negociada de cada flujo: formato, si el motor convierte (`AUTOCONVERTPCM`), tamaño de buffer, periodo, `GetStreamLatency` y registro MMCSS. Después, una línea por segundo y un resumen final.

- **ring fill**: tramas en el buffer circular entre captura y reproducción, medidas en cada escritura del hilo de render antes de leer (mín / media / máx, en tramas y ms). La reproducción espera en silencio hasta que el buffer contiene **un periodo de captura completo más una petición de render** ("priming"); así las ráfagas de captura (p. ej. 480 tramas) no provocan underruns cuando el render pide trozos menores (p. ej. 128). Lo que exceda ese umbral en el arranque (la captura empieza antes que el render) se descarta y se muestra en `start-up backlog discarded`, para que no se convierta en latencia permanente. Ese arranque no se contabiliza en las cifras.
- **underruns**: veces que el render pidió más tramas de las disponibles (se rellenan con silencio) y cuántas tramas faltaron.
- **overruns**: veces que la captura no cupo en el buffer circular (se descarta lo que sobra) y cuántas tramas se perdieron.
- **discontinuities**: discontinuidades de datos que WASAPI señala en la captura.
- **ring-fill drift** (deriva): pendiente por mínimos cuadrados de la media de ocupación de cada segundo, en tramas/s y ms/s. Captura y render tienen relojes independientes: positivo significa que el reloj de captura va más rápido (el buffer se llena), negativo que se vacía. Es la cifra que hará falta para la compensación de deriva futura. Si hay under/overruns, el buffer queda recortado y la deriva real es mayor que la mostrada. Necesita al menos 3 s de ejecución.
- **render padding target / render buffer padding after each write**: objetivo configurado (`--render-periods` × periodo) y padding medio medido tras cada escritura; deben coincidir si el render sigue el ritmo.
- **estimated end-to-end latency**: estimación de la latencia de extremo a extremo con la fórmula

  ```
  periodo de captura + ocupación media del ring + padding medio de render (cola mantenida cerca del objetivo)
  ```

  No incluye el retardo del ADC/USB/controlador del micrófono ni el del dispositivo de salida; es el mínimo atribuible al software en modo compartido. `GetStreamLatency` (que reporta el motor) se muestra aparte, solo como referencia.

## Cómo leer la salida de `mute-watch`

`mute-watch --capture <texto> [--seconds <n>]` (por defecto 30 s) averigua cómo aparece en el PC el botón táctil de silencio. Es de solo lectura (solo llama a `GetMute`, `GetMasterVolumeLevelScalar` y `GetMasterVolumeLevel`) y captura el audio en modo compartido sin reproducir nada. Toca el botón mientras corre.

Observa dos cosas a la vez; cada línea lleva el tiempo en segundos desde el inicio y solo se imprime cuando algo cambia (más el estado inicial):

- **`endpoint`**: el hilo principal consulta `IAudioEndpointVolume` cada 50 ms (mute, volumen escalar y dB). Una línea `MUTE off -> ON` significa que el botón se refleja como silencio del endpoint en Windows.
- **`audio`**: el hilo de captura analiza ventanas de 100 ms. `DIGITAL SILENCE` indica que todas las muestras de todos los canales valen exactamente 0.0 (el silencio lo hace el hardware o el controlador); `signal` es cualquier otra cosa, incluido ruido de fondo muy bajo. La línea muestra el pico de cada canal. El tiempo es el del final de la ventana, con una precisión de unos 100 ms.
- **`channels`**: indica si ambos canales son idénticos bit a bit en la ventana (típico de un micrófono mono presentado como estéreo).

Combinaciones posibles: solo cambia `endpoint` (silencio por software, el audio sigue); solo cambia `audio` (silencio por hardware o controlador, Windows no se entera); cambian ambos (lo más cómodo para la aplicación).

El resumen final da: cambios de mute, cambios de volumen, transiciones señal/silencio digital, tiempo total en silencio digital, pico mínimo y máximo por ventana, si izquierda y derecha fueron idénticas en toda la ejecución, paquetes marcados `AUDCLNT_BUFFERFLAGS_SILENT` por WASAPI y discontinuidades.

## Cómo leer la salida de `cable-loop`

`cable-loop --render <texto> --capture <texto> [--seconds <n>] [--low-latency] [--allow-any-render]` (por defecto 10 s) mide el retardo interno de un cable virtual. Uso previsto: `--render "CABLE Input" --capture "CABLE Output"`. Genera un clic por segundo (8 tramas a 0,8 en todos los canales; el primero a los 0,5 s; `--seconds` clics en total) en el flujo de render, captura el otro extremo y detecta la primera muestra con magnitud mayor que 0,25. Escucha 1 s más al final. Se niega a ejecutarse si el dispositivo de render no contiene `CABLE`, salvo con `--allow-any-render`.

Las dos marcas de tiempo salen de un reloj común, `QueryPerformanceCounter` (unidades de 100 ns):

- **Render**: QPC leído justo antes de entregar el buffer a WASAPI (`ReleaseBuffer`) más el desplazamiento del clic dentro de ese buffer.
- **Captura**: la posición QPC que WASAPI devuelve con cada paquete (`IAudioCaptureClient::GetBuffer`, instante de su primera trama) más el desplazamiento de la muestra detectada en el paquete. Si el controlador marca esa marca como inválida se usa el QPC de `GetBuffer` menos la duración del paquete; el resumen cuenta cuántos paquetes usaron cada método.
- **Error esperado**: del orden de un periodo de buffer (el de render y el de captura se imprimen), porque la hora de entrega solo dice cuándo se encoló el audio y la marca de captura es tan precisa como el reloj de paquetes del controlador.

Por cada clic se imprimen dos cifras en tramas y ms:

- **A** (`write->detect`): desde la posición de escritura hasta la detección; incluye el audio que ya estaba en cola en nuestro buffer de render.
- **B** (`play-out->detect`): desde la reproducción prevista (posición de escritura + padding por delante del clic) hasta la detección; es el retardo del motor de render + cable + motor de captura, y la cifra a usar como retardo del cable. Con `queued ahead 0 fr` (lo habitual) A y B coinciden.

El resumen da el mínimo, la media y el máximo de A y B, los clics perdidos (sin detección), las detecciones espurias (otro audio por el cable) y los contadores de paquetes. El flujo de captura de `CABLE Output` no baja de 10 ms de periodo aunque se use `--low-latency` (ver `devices`).

## Limitaciones conocidas

- No hay compensación de deriva: ante under/overruns solo se inserta silencio o se descartan tramas, y se cuentan.
- La frecuencia interna es la del micrófono. Si la salida usa otra, se pide conversión al motor (`AUTOCONVERTPCM | SRC_DEFAULT_QUALITY`) en el lado que la necesita. Con `--low-latency` esa conversión puede ser rechazada por `IAudioClient3`; en ese caso pon ambos dispositivos a la misma frecuencia en la configuración de sonido de Windows.
- La conversión de canales (mono a estéreo o cualquier otra combinación) duplica o promedia canales; no hay mezcla ponderada.

## Pruebas

```powershell
cargo test -p fs-latency-probe
cargo clippy -p fs-latency-probe --all-targets -- -D warnings
```

Las pruebas cubren la lógica pura (argumentos de todos los comandos, selección por subcadena, conversión de canales, estadísticas, tramas a ms y formatos, aritmética del padding objetivo y del priming, clasificación de ventanas de silencio digital e identidad de canales, generación y detección de clics, emparejamiento y estadísticas de retardo, y la comprobación de que el render es un `CABLE`). Las rutas que abren dispositivos (`run`, `mute-watch`, `cable-loop`) necesitan hardware y se verifican manualmente.
