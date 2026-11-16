# Fase 6.3 — Enrutamiento por aplicación

Cómo la app cambia el dispositivo de salida de otra aplicación, de dónde sale la declaración de la API, qué builds de Windows cubre y qué pasa cuando no funciona.

## API usada

Windows no documenta ninguna API para elegir el dispositivo de salida de otro proceso. La página de Windows «Mezclador de volumen» (antes «Volumen de la aplicación y preferencias del dispositivo») usa una interfaz interna: la fábrica de activación WinRT de la clase `Windows.Media.Internal.AudioPolicyConfig`. Se obtiene con `RoGetActivationFactory` y expone, entre otros, tres métodos:

| Método | Uso en la app |
|---|---|
| `SetPersistedDefaultAudioEndpoint(pid, flujo, rol, HSTRING)` | Asignar una salida a una app (cadena vacía = volver al predeterminado de Windows). |
| `GetPersistedDefaultAudioEndpoint(pid, flujo, rol, out HSTRING)` | Leer dónde suena cada app (cadena vacía = sigue al predeterminado). |
| `ClearAllPersistedApplicationDefaultEndpoints()` | «Restablecer todo», igual que el botón de Windows. |

Detalles comprobados:

- **Formato del ID.** El ID del dispositivo no es el de MMDevice: es la ruta de interfaz `\\?\SWD#MMDEVAPI#{id}#{e6327cad-dcec-4949-ae8a-991e976a79d2}` (`DEVINTERFACE_AUDIO_RENDER`). La app lo construye al escribir y lo deshace al leer (`pack_render_id` / `unpack_render_id` en `crates/routing/src/policy.rs`).
- **Roles.** Se asignan `eConsole` y `eMultimedia` a la vez, igual que hacen EarTrumpet y la página de Windows, y se lee `eMultimedia`. Las comunicaciones siguen al predeterminado de comunicaciones de Windows.
- **Persistencia.** Windows guarda estas rutas por ejecutable (registro `HKCU\Software\Microsoft\Internet Explorer\LowRegistry\Audio\PolicyConfig\PropertyStore`) y las conserva entre reinicios. La app no guarda copia: lee el estado de vuelta en cada refresco (cada 2 s y tras cada cambio).
- **Procesos sin audio.** `Get` y `Set` devuelven `E_INVALIDARG` (`0x80070057`) en cualquier proceso que no tenga contexto de audio en Windows.
  - Medido en esta máquina: 22 de 387 procesos respondían, justo los que tenían audio (Chrome, Discord, el Explorador…). También fallan los procesos que ya terminaron.
  - La app trata ese código como «esta app no se puede enrutar ahora», no como un fallo de la API.

## Fuentes

- **EarTrumpet** (licencia MIT; la licencia excluye a tres entidades concretas, entre las que no está este proyecto personal): <https://github.com/File-New-Project/EarTrumpet>.
  - `EarTrumpet/Interop/MMDeviceAPI/IAudioPolicyConfigFactoryVariantFor21H2.cs` y `IAudioPolicyConfigFactoryVariantForDownlevel.cs`: orden de la vtable e IID de cada variante.
  - `EarTrumpet/Interop/Helpers/AudioPolicyConfigFactory.cs` y `EarTrumpet/Extensions/OperatingSystemExtensions.cs`: selección por build (`Version21H2 = 21390`).
  - `EarTrumpet/DataModel/WindowsAudio/Internal/AudioPolicyConfigService.cs`: formato del ID y roles.
  - El commit que introdujo la variante 21H2 es `575de23` (2021-07-08).
- Las declaraciones en Rust (`crates/routing/src/windows_policy.rs`) están escritas a partir de esa descripción, no copiadas.

## Declaración y builds cubiertas

La fábrica hereda de `IInspectable`. Tras sus 6 métodos base hay 19 que la app no usa (grupos de volumen, timbre, app de chat) y, a continuación, `Set`, `Get` y `ClearAll`, que ocupan las posiciones 25, 26 y 27 de la vtable contando desde 0.

**Las dos variantes tienen la misma disposición; solo cambia el IID.** El encargo suponía que la vtable cambiaba entre builds, pero en las fuentes solo cambia el IID. Por eso:

- Pedir el IID equivocado hace fallar la activación con `E_NOINTERFACE`.
- Ese fallo apaga la función: nunca se llama a una posición incorrecta.

| Build de Windows | Variante | IID |
|---|---|---|
| < 19041 | desconocida → **no soportado** | — |
| 19041 – 21389 (Windows 10 2004 a 22H2) | `downlevel` | `2a59116d-6c4f-45e0-a74f-707e3fef9258` |
| ≥ 21390 (Windows 11) | `21h2` | `ab3d4648-e242-459f-b02f-541c70306324` |

La build se lee con `RtlGetVersion`, que no está sujeta a los ajustes de compatibilidad de `GetVersionEx`.

**Verificado en esta máquina:** Windows 11 IoT Enterprise LTSC 2024, build **26100**, variante `21h2`.
- Las pruebas `#[ignore]` de `crates/routing/tests/windows_policy.rs` pasan: `Set`/`Get`/`Clear` en ida y vuelta, y error por proceso en procesos sin audio.
- La prueba de extremo a extremo `live_browser_route_round_trip` (en `crates/core-service/src/routing_service.rs`) pasa con Chrome abierto: se envió a otra salida, Windows devolvió esa ruta al leerla y se restauró al predeterminado. Justo después del cambio, la sesión seguía listada en la salida anterior: Windows mueve el flujo de forma asíncrona. La ruta y el aviso `app_routed_virtual` se actualizan al momento; los hallazgos que dependen del dispositivo de la sesión se actualizan en el siguiente refresco (40 ms con el mezclador visible, 2 s si no).
- La prueba de `ClearAll` no se ejecutó (ver riesgos).
- La variante `downlevel` no se ha probado: no hay un Windows 10 a mano.

## Qué pasa si no está disponible

`RouteWorker` (en `crates/routing/src/policy.rs`) ejecuta la política en un hilo propio con COM MTA, separado del worker de sesiones y del hilo de audio. Pasa a «no soportado» en cualquiera de estos casos:

- la build es desconocida;
- falla `CoInitializeEx` o la activación;
- una llamada devuelve un error distinto de `E_INVALIDARG`;
- una llamada tarda más de 3 s.

Una vez no soportado:

- **Durante la sesión:** el estado se mantiene hasta reiniciar la app y no se vuelve a llamar a la API.
- **Hilo colgado:** si el hilo de la política se queda bloqueado, solo se pierde ese hilo; las sesiones, la UI y el audio siguen funcionando.
- **En el mezclador:** se ve el motivo técnico (paso que falló y `HRESULT`), las instrucciones manuales y un botón que abre `ms-settings:apps-volume`, en lugar de controles que no hacen nada.

## Reglas de uso en la app

- Solo se cambia la salida de otra app por una acción explícita del usuario.
- La tarjeta muestra si la salida es propia de la app o la predeterminada de Windows, y permite deshacerlo:
  - «Predeterminado de Windows» para una app;
  - «Restablecer todo», con confirmación, para todas.
- Nunca se enruta:
  - la propia Fifine Studio: su micrófono y monitoreo no cambian;
  - los sonidos del sistema;
  - un proceso que no esté en la lista de sesiones;
  - un dispositivo que no esté activo.
- Tras cada cambio se releen sesiones y rutas, de modo que los hallazgos de Stream Safe se actualizan al momento:
  - Una app enviada a un cable virtual genera el aviso `stream_safe.app_routed_virtual`.
  - Si esa app es de comunicación, aparece el problema `communications_app_virtual`.

## Riesgos

- **API no documentada.** Microsoft puede cambiarla en cualquier actualización. Si cambian el IID, la activación falla y la app pasa a manual. Si cambiaran la disposición manteniendo el IID (no ha ocurrido hasta ahora), se llamaría a un método equivocado. Las pruebas reales sirven para detectarlo tras cada actualización grande de Windows.
- **«Restablecer todo» es global.** Borra las rutas de todas las apps de la máquina, también las que no están abiertas y las elegidas desde Windows (es lo mismo que hace el botón de Windows). Por eso pide confirmación. En esta máquina el almacén tiene 1548 entradas de política de audio, así que la prueba real de `ClearAll` exige `FS_ALLOW_CLEAR_ALL=1` y no se ha ejecutado.
- **Enviar una app al cable virtual.** Su sonido entra en el micrófono, que es justo lo que vigila Stream Safe; la app lo marca como aviso. Además, el motor abre `CABLE Input` en modo exclusivo, así que una app enviada ahí puede quedarse sin sonido mientras el motor está en marcha.
- **Apps que eligen su propio dispositivo** (Discord, OBS, juegos con selector de salida). La ruta de Windows solo afecta al flujo que usa el dispositivo predeterminado; si la app abre un dispositivo concreto, manda la app.

## Fuera de alcance de esta ronda

- **6.1 Loopback por proceso:** aplazado. Solo hacía falta para alimentar la mezcla Stream (6.5).
- **6.5 Mezcla Stream:** solo se muestra la opción deshabilitada con su explicación.
  - Si se detecta un segundo cable (VB-Cable A o B), aparece con aspecto habilitado, pero dice «aún no disponible».
  - OBS ya captura el audio por app con «Captura de audio de aplicación».
