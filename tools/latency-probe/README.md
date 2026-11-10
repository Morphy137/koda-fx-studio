# latency-probe

Prototipo de investigación de la Fase 0 (tarea 0.4). Mide qué latencia puede entregar realmente **WASAPI en modo compartido** con el hardware de esta máquina (Fifine K688 + dispositivo de salida), para fijar un presupuesto de latencia realista.

- Solo modo compartido, orientado a eventos. **Nunca abre un dispositivo en modo exclusivo**, así que el micrófono sigue disponible para otras aplicaciones.
- Los hilos de audio no reservan memoria, no usan locks, no imprimen y se registran en MMCSS como "Pro Audio". Las estadísticas se publican con atómicos y solo imprime el hilo principal.

## Advertencia

> **`run` reproduce el micrófono en la salida elegida.** Usa auriculares o VB-Cable (`CABLE Input`) como salida. **Nunca altavoces**: provocarías realimentación (acople) y un pitido fuerte.

`devices` es de solo lectura y no emite ningún sonido.

## Uso

Desde la raíz del repositorio:

```powershell
# Listar dispositivos activos y sus periodos (comando por defecto)
cargo run -p fs-latency-probe -- devices

# 10 s con el periodo por defecto (10 ms), micrófono -> auriculares
cargo run -p fs-latency-probe -- run --capture "fifine" --render "Audifonos"

# 30 s pidiendo el periodo mínimo del motor (IAudioClient3)
cargo run -p fs-latency-probe -- run --capture "fifine" --render "CABLE Input" --seconds 30 --low-latency
```

Opciones de `run`:

| Opción | Significado |
| --- | --- |
| `--capture <texto>` | Subcadena (sin distinguir mayúsculas) del nombre del micrófono. Obligatoria. |
| `--render <texto>` | Subcadena del nombre del dispositivo de salida. Obligatoria. |
| `--seconds <n>` | Duración, de 1 a 3600 (por defecto 10). |
| `--low-latency` | Inicializa con `IAudioClient3::InitializeSharedAudioStream` y el periodo mínimo del motor. Sin esta opción usa `Initialize` con el periodo por defecto. |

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

- **ring fill**: tramas en el buffer circular entre captura y reproducción, medidas en cada despertar del hilo de render antes de leer (mín / media / máx, en tramas y ms). La reproducción espera en silencio hasta que el buffer contiene una petición completa ("priming"), y ese arranque no se contabiliza.
- **underruns**: veces que el render pidió más tramas de las disponibles (se rellenan con silencio) y cuántas tramas faltaron.
- **overruns**: veces que la captura no cupo en el buffer circular (se descarta lo que sobra) y cuántas tramas se perdieron.
- **discontinuities**: discontinuidades de datos que WASAPI señala en la captura.
- **ring-fill drift** (deriva): pendiente por mínimos cuadrados de la media de ocupación de cada segundo, en tramas/s y ms/s. Captura y render tienen relojes independientes: positivo significa que el reloj de captura va más rápido (el buffer se llena), negativo que se vacía. Es la cifra que hará falta para la compensación de deriva futura. Si hay under/overruns, el buffer queda recortado y la deriva real es mayor que la mostrada. Necesita al menos 3 s de ejecución.
- **estimated end-to-end latency**: estimación de la latencia de extremo a extremo con la fórmula

  ```
  periodo de captura + ocupación media del ring + padding medio del buffer de render
  ```

  No incluye el retardo del ADC/USB/controlador del micrófono ni el del dispositivo de salida; es el mínimo atribuible al software en modo compartido. `GetStreamLatency` (que reporta el motor) se muestra aparte, solo como referencia.

## Limitaciones conocidas

- No hay compensación de deriva: ante under/overruns solo se inserta silencio o se descartan tramas, y se cuentan.
- La frecuencia interna es la del micrófono. Si la salida usa otra, se pide conversión al motor (`AUTOCONVERTPCM | SRC_DEFAULT_QUALITY`) en el lado que la necesita. Con `--low-latency` esa conversión puede ser rechazada por `IAudioClient3`; en ese caso pon ambos dispositivos a la misma frecuencia en la configuración de sonido de Windows.
- La conversión de canales (mono a estéreo o cualquier otra combinación) duplica o promedia canales; no hay mezcla ponderada.

## Pruebas

```powershell
cargo test -p fs-latency-probe
cargo clippy -p fs-latency-probe --all-targets -- -D warnings
```

Las pruebas cubren la lógica pura (argumentos, selección por subcadena, conversión de canales, estadísticas, tramas a ms y formatos). La ruta `run` necesita hardware y se verifica manualmente.
