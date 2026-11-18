# latency-probe

Prototipo de investigación de la Fase 0 (tarea 0.4). Mide qué latencia puede entregar realmente **WASAPI en modo compartido** con el hardware de esta máquina (Fifine K688 + dispositivo de salida), para fijar un presupuesto de latencia realista. Además incluye comandos de investigación: `mute-watch` (cómo se ve en el PC el botón táctil de silencio del micrófono), `cable-loop` (retardo interno de un cable virtual) y `exclusive-formats` (formatos que acepta un cable virtual en modo exclusivo).

- Modo compartido, orientado a eventos, salvo la opción `--exclusive-render` (ver más abajo): el flujo de **salida** puede abrirse en modo exclusivo **solo si el dispositivo es un cable virtual (`CABLE`)**. La **captura** (el micrófono o `CABLE Output`) es siempre compartida y no existe ninguna opción para abrirla en exclusivo, así que el micrófono sigue disponible para otras aplicaciones.
- Los hilos de audio no reservan memoria, no usan locks, no imprimen y se registran en MMCSS como "Pro Audio". Las estadísticas se publican con atómicos (o colas SPSC preasignadas) y solo imprime el hilo principal.
- **Nunca cambia ningún ajuste del dispositivo**: no hay `SetMute`, `SetMasterVolume*` ni cambios de dispositivo predeterminado.

## Advertencia

> **`run` reproduce el micrófono en la salida elegida.** Usa auriculares o VB-Cable (`CABLE Input`) como salida. **Nunca altavoces**: provocarías realimentación (acople) y un pitido fuerte.

`cable-loop` reproduce clics, y por seguridad **se niega a ejecutarse** si el nombre del dispositivo de salida no contiene `CABLE` (salvo que se pase `--allow-any-render`).

`devices`, `mute-watch` y `exclusive-formats` son de solo lectura y no emiten ningún sonido.

> **`--exclusive-render` solo se acepta con un dispositivo de salida cuyo nombre contenga `CABLE`** (sin distinguir mayúsculas). Con cualquier otro dispositivo el programa termina con un error antes de abrir ningún flujo, y **no hay opción para saltarse la comprobación** (`--allow-any-render` no la afecta). El modo exclusivo expulsa a los demás clientes del dispositivo; ver «Efectos sobre otras aplicaciones».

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

# Lo mismo con la salida en modo exclusivo (solo cables virtuales)
cargo run -p fs-latency-probe -- cable-loop --render "CABLE Input" --capture "CABLE Output" --exclusive-render

# Micrófono -> CABLE Input con la salida en modo exclusivo
cargo run -p fs-latency-probe -- run --capture "fifine" --render "CABLE Input" --exclusive-render --seconds 20

# Formatos que acepta el cable en modo exclusivo (no abre ningún flujo)
cargo run -p fs-latency-probe -- exclusive-formats --render "CABLE Input"
```

Opciones de `run`:

| Opción | Significado |
| --- | --- |
| `--capture <texto>` | Subcadena (sin distinguir mayúsculas) del nombre del micrófono. Obligatoria. |
| `--render <texto>` | Subcadena del nombre del dispositivo de salida. Obligatoria. |
| `--seconds <n>` | Duración, de 1 a 3600 (por defecto 10). |
| `--low-latency` | Inicializa con `IAudioClient3::InitializeSharedAudioStream` y el periodo mínimo del motor. Sin esta opción usa `Initialize` con el periodo por defecto. |
| `--render-periods <n>` | Periodos del dispositivo de salida que el bucle de render mantiene en cola (entero ≥ 1, por defecto 1). El render ya no rellena todo el buffer del dispositivo: en cada evento escribe solo `objetivo − padding actual` tramas, con objetivo = `n × periodo` (acotado al tamaño del buffer). El prerrelleno de silencio inicial usa el mismo objetivo. No se aplica con `--exclusive-render`. |
| `--exclusive-render` | Abre el flujo de **salida** en `AUDCLNT_SHAREMODE_EXCLUSIVE`, orientado a eventos. Solo para dispositivos `CABLE` (ver «Modo exclusivo»). `--low-latency` sigue aplicándose a la captura. También lo acepta `cable-loop`. |

Si el texto no coincide con ningún dispositivo, o coincide con varios, el programa termina con un error que lista los nombres disponibles. Un nombre idéntico al texto (sin distinguir mayúsculas) gana a los que solo lo contienen.

## Modo exclusivo (`--exclusive-render`, `exclusive-formats`)

Objetivo: comprobar si el audio que enviamos a `CABLE Input` en modo exclusivo, que no pasa por el motor de audio de Windows, sigue llegando a `CABLE Output` pero deja de ser visible para las capturas de bucle por proceso (que interceptan los flujos del modo compartido).

- **Protección**: antes de abrir ningún flujo se comprueba que el dispositivo es de salida y que su nombre contiene `CABLE`. No hay forma de saltársela, y la captura nunca puede abrirse en exclusivo (ni siquiera existe una opción para pedirlo).
- **Formato**: el modo exclusivo no usa el formato de mezcla compartido. Se consulta `IAudioClient::IsFormatSupported(EXCLUSIVE)` con los candidatos, a la frecuencia interna (la del micrófono; 48 kHz en esta máquina) y el número de canales del cable (estéreo), y se elige el primero aceptado en este orden: 32 bits float, 24 bits en contenedor de 32, 24 bits empaquetado (3 bytes) y 16 bits PCM. Se imprime el veredicto de cada uno. Las tramas internas `f32` se convierten en el bucle de render sin reservar memoria: se limitan a [−1, 1], NaN pasa a silencio y se escalan por 2^(n−1)−1 con redondeo; el PCM de 24 bits en contenedor de 32 va alineado a la izquierda.
- **Buffer**: se usa el periodo mínimo de `GetDevicePeriod`. En modo exclusivo orientado a eventos el periodo es igual al buffer y en cada evento se escribe el buffer entero. Si el controlador responde `AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED`, se recalcula la duración alineada a partir del tamaño que devuelve el cliente fallido, se crea un cliente nuevo y se reintenta una vez (el informe indica `re-aligned`).
- **`exclusive-formats --render <texto>`**: solo llama a `IsFormatSupported` (48 kHz, estéreo) y a `GetDevicePeriod`; no abre ningún flujo ni emite sonido. Aplica la misma protección `CABLE`.

### Cómo leer la salida

El informe del flujo de salida muestra `mode: EXCLUSIVE, event-driven (bypasses the Windows audio engine)`, el formato del dispositivo, la tabla de formatos aceptados y rechazados, los periodos por defecto y mínimo, la duración de buffer pedida, el tamaño de buffer y el periodo (igual al buffer). En el resumen de `run` desaparece el «padding objetivo» (aquí se entrega el buffer entero) y la estimación de latencia sustituye el término de padding por el del buffer exclusivo. Esa estimación no incluye ningún retardo del motor de Windows (no existe en este modo), pero el controlador puede retener más de un buffer. En `cable-loop` el «padding por delante» de un clic no es observable en modo exclusivo y se registra como 0, así que A y B coinciden.

### Efectos sobre otras aplicaciones

- Mientras un flujo exclusivo está abierto sobre `CABLE Input`, cualquier cliente compartido nuevo falla con `AUDCLNT_E_DEVICE_IN_USE` (`0x8889000A`), igual que un segundo cliente exclusivo.
- Abrir el flujo exclusivo con un cliente compartido ya activo en `CABLE Input` **lo expulsa**: el cliente compartido recibe `AUDCLNT_E_DEVICE_INVALIDATED` (`0x88890004`).
- Los lectores de `CABLE Output` (capturas compartidas) no se ven afectados.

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

`cable-loop --render <texto> --capture <texto> [--seconds <n>] [--low-latency] [--allow-any-render] [--exclusive-render]` (por defecto 10 s) mide el retardo interno de un cable virtual. Uso previsto: `--render "CABLE Input" --capture "CABLE Output"`. Genera un clic por segundo (8 tramas a 0,8 en todos los canales; el primero a los 0,5 s; `--seconds` clics en total) en el flujo de render, captura el otro extremo y detecta la primera muestra con magnitud mayor que 0,25. Escucha 1 s más al final. Se niega a ejecutarse si el dispositivo de render no contiene `CABLE`, salvo con `--allow-any-render`.

Las dos marcas de tiempo salen de un reloj común, `QueryPerformanceCounter` (unidades de 100 ns):

- **Render**: QPC leído justo antes de entregar el buffer a WASAPI (`ReleaseBuffer`) más el desplazamiento del clic dentro de ese buffer.
- **Captura**: la posición QPC que WASAPI devuelve con cada paquete (`IAudioCaptureClient::GetBuffer`, instante de su primera trama) más el desplazamiento de la muestra detectada en el paquete. Si el controlador marca esa marca como inválida se usa el QPC de `GetBuffer` menos la duración del paquete; el resumen cuenta cuántos paquetes usaron cada método.
- **Error esperado**: del orden de un periodo de buffer (el de render y el de captura se imprimen), porque la hora de entrega solo dice cuándo se encoló el audio y la marca de captura es tan precisa como el reloj de paquetes del controlador.

Por cada clic se imprimen dos cifras en tramas y ms:

- **A** (`write->detect`): desde la posición de escritura hasta la detección; incluye el audio que ya estaba en cola en nuestro buffer de render.
- **B** (`play-out->detect`): desde la reproducción prevista (posición de escritura + padding por delante del clic) hasta la detección; es el retardo del motor de render + cable + motor de captura, y la cifra a usar como retardo del cable. Con `queued ahead 0 fr` (lo habitual) A y B coinciden.

El resumen da el mínimo, la media y el máximo de A y B, los clics perdidos (sin detección), las detecciones espurias (otro audio por el cable) y los contadores de paquetes. El flujo de captura de `CABLE Output` no baja de 10 ms de periodo aunque se use `--low-latency` (ver `devices`).

## Limitaciones conocidas

- El modo exclusivo solo existe para la salida de un cable virtual. No se ha comprobado qué hace una captura de bucle de **dispositivo** (en vez de por proceso) con un flujo exclusivo.

- No hay compensación de deriva: ante under/overruns solo se inserta silencio o se descartan tramas, y se cuentan.
- La frecuencia interna es la del micrófono. Si la salida usa otra, se pide conversión al motor (`AUTOCONVERTPCM | SRC_DEFAULT_QUALITY`) en el lado que la necesita. Con `--low-latency` esa conversión puede ser rechazada por `IAudioClient3`; en ese caso pon ambos dispositivos a la misma frecuencia en la configuración de sonido de Windows.
- La conversión de canales (mono a estéreo o cualquier otra combinación) duplica o promedia canales; no hay mezcla ponderada.

## Pruebas

```powershell
cargo test -p fs-latency-probe
cargo clippy -p fs-latency-probe --all-targets -- -D warnings
```

Las pruebas cubren la lógica pura (argumentos de todos los comandos, selección por subcadena, conversión de canales, estadísticas, tramas a ms y formatos, aritmética del padding objetivo y del priming, clasificación de ventanas de silencio digital e identidad de canales, generación y detección de clics, emparejamiento y estadísticas de retardo, la comprobación de que el render es un `CABLE`, el permiso de modo exclusivo solo para salidas `CABLE`, la construcción de los formatos candidatos, la conversión `f32` a PCM de 16, 24 y 32 bits con recorte y la aritmética de alineación del buffer). Las rutas que abren dispositivos (`run`, `mute-watch`, `cable-loop`, `exclusive-formats`) necesitan hardware y se verifican manualmente.
