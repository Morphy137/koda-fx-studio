# Instalador de Windows — Koda FX

> Arquitectura del instalador y del primer uso: `docs/architecture.md` (sección 11) y `docs/implementation/phase-9-polish-and-release.md`.

Instalador NSIS generado por el bundler de Tauri 2 (tarea 9.6). Solo Windows 10 2004+ / 11 x64.

## Compilar

Un solo comando compila los dos instaladores (la primera vez: `npm ci` en `app/` y
`cargo install --locked cargo-about --features cli`):

```powershell
# Desde la raíz del repo
./scripts/build-setup.ps1           # app + instalador NSIS + Koda FX Setup (~30 min desde cero)
./scripts/build-setup.ps1 -SkipApp  # reutiliza el NSIS ya compilado (solo la UI y el setup)
```

Salidas:

- `target/release/bundle/nsis/Koda FX_<versión>_x64-setup.exe`: instalador NSIS clásico
  (artefacto propio y carga útil del setup).
- `target/release/bundle/setup/Koda FX Setup <versión>.exe`: el instalador con la marca de
  Koda FX (ver «Koda FX Setup» más abajo). Es el que se reparte.

El script comprueba que la versión coincide en `Cargo.toml`, `tauri.conf.json` y
`app/package.json`, y genera el archivo de licencias de terceros
(`scripts/generate-licences.mjs`), que el NSIS incluye mediante
`app/src-tauri/tauri.licences.conf.json` (ver `THIRD_PARTY_NOTICES.md`). El asistente se compila
con el perfil `release-setup` (LTO `thin`, salida en `target/release-setup/`); la app sigue en
`release`.

Al subir una etiqueta `vA.B.C`, `.github/workflows/release.yml` ejecuta este script y crea un
**borrador** de release en GitHub con `KodaFX-Setup-A.B.C.exe`; las notas se escriben a mano
antes de publicarlo. No se firma nada.

Solo el NSIS (sin el asistente con marca), desde `app/`: `npm run tauri build`.

Salida: `target/release/bundle/nsis/Koda FX_<versión>_x64-setup.exe` (el directorio `target/` es
el de la raíz del workspace). Es el único destino: `bundle.targets` es `["nsis"]`, sin MSI.

Las imágenes del asistente (`app/src-tauri/installer/header.bmp` 150×57 y `sidebar.bmp`
164×314, BMP de 24 bits) se generan a partir de `icons/icon.png` con
`python app/src-tauri/installer/make_images.py` (Pillow). Solo hace falta volver a ejecutarlo si
cambia el icono.

El icono (perilla de efectos en crema y naranja) sale de `app/src-tauri/icons/source.svg`. Para
regenerarlo: desde `app/`, `npx tauri icon src-tauri/icons/source.svg` (borrar las carpetas
`android/` e `ios/` que crea); luego, desde la raíz, `python app/src-tauri/icons/make_small.py`,
que quita el riel de fondo y la forma de onda de las versiones de 32 px o menos.
`app/static/favicon.png` es una copia de `icons/128x128.png`, y `app/src/setup/Mascot.svelte`
repite la geometría del SVG.

## Qué hace el instalador

| Aspecto | Configuración |
|---|---|
| Ámbito | Por usuario (`installMode: currentUser`): sin permisos de administrador, en `%LOCALAPPDATA%\Koda FX` |
| Idiomas | Inglés y español, con selector de idioma al iniciar (instalador y desinstalador) |
| Accesos directos | Menú Inicio siempre; escritorio opcional (casilla en la página final; en modo silencioso se crea salvo con `/NS`) |
| WebView2 | Si falta, descarga el bootstrapper oficial de Microsoft y lo instala en silencio (necesita internet). Windows 11 ya lo trae |
| Inicio con Windows | El desinstalador de Tauri borra el valor `HKCU\...\Run\Koda FX` (salvo en actualizaciones); `autostart.rs` fija ese nombre (`RUN_ENTRY_NAME`) y un test lo compara con `productName` |
| Desinstalación | Quita la app, los accesos directos y la entrada de «Aplicaciones instaladas». Los datos del usuario se conservan salvo que se marque «Eliminar los datos de la aplicación» |
| Datos del usuario | `%APPDATA%\KodaFX` (ajustes, presets, voces, sonidos, respuestas al impulso) y, de versiones antiguas, `%APPDATA%\FifineStudio`. La casilla de Tauri solo borra las carpetas del identificador (`%APPDATA%\com.morphy.kodafx`, `%LOCALAPPDATA%\com.morphy.kodafx`, caché de WebView2); el hook `installer/hooks.nsh` borra además las dos anteriores. Una actualización nunca las borra |
| Metadatos | Editor `Morphy137`, copyright, descripciones corta y larga, categoría `Music` |

## Dependencias en tiempo de ejecución (auditoría)

- **Runtime de Visual C++:** no hace falta el redistribuible. `tauri-build` enlaza el CRT de forma
  estática (`build.windows.staticVCRuntime`, activo por defecto); el `.exe` no importa
  `VCRUNTIME140.dll` ni `MSVCP140.dll` (comprobado en la tabla de importaciones del binario: solo
  DLL del sistema y la CRT universal `api-ms-win-crt-*`, que Windows 10+ ya incluye).
- **DeepFilterNet 3 (`crates/denoise-hq`):** el modelo va embebido en el binario
  (`include_bytes!` en `deep-filter-rt`), inferencia en CPU con `tract`. Sin archivos ni DLL extra.
- **Reverb de convolución:** no trae respuestas al impulso de fábrica; las que importa el usuario
  se copian a `%APPDATA%\KodaFX`. Nada que empaquetar.
- **ONNX Runtime / DirectML:** descartados (8.1); no hay DLL.
- **WebView2Loader.dll:** no se necesita; `webview2-com` lo enlaza de forma estática.
- Por tanto no hay `bundle.resources`: el instalador lleva solo `koda-fx.exe` (~36 MiB) y
  `uninstall.exe`. Instalador resultante: ~14,5 MiB (LZMA).

## VB-Cable no va incluido

VB-Cable es un controlador firmado de VB-Audio con licencia propia (donationware) y no se puede
redistribuir dentro del instalador. El usuario lo instala desde
<https://vb-audio.com/Cable/> (ejecutar `VBCABLE_Setup_x64.exe` como administrador y reiniciar).
Sin VB-Cable el motor no arranca (necesita una salida para la voz), salvo que se elija otra
salida en la pantalla Dispositivo. El asistente de primer uso (9.1) lo detecta, busca el paquete
oficial que el usuario descargó (`VBCABLE_Driver_Pack*.zip` en Descargas o el archivo que elija),
comprueba la firma de VB-Audio y lanza su instalador con elevación; nunca lo descarga ni lo
redistribuye.

## SmartScreen y firma de código

El instalador **no está firmado**. Al ejecutarlo, Windows SmartScreen muestra «Windows protegió tu
PC»: pulsar **Más información → Ejecutar de todas formas**. Es esperable para un binario sin
firma y sin reputación; no indica un problema del instalador.

Opciones si algún día se quiere firmar (no necesario para uso personal):

- **Azure Trusted Signing** (la vía más barata hoy): configurar `bundle.windows.signCommand` con
  la herramienta `trusted-signing-cli`.
- **Certificado OV/EV** en un token o HSM: `bundle.windows.certificateThumbprint`,
  `digestAlgorithm: "sha256"` y `timestampUrl`. Un certificado EV elimina el aviso de SmartScreen
  desde el primer día; uno OV necesita acumular reputación.
- Tauri firma tanto el `.exe` de la app como el instalador y el desinstalador cuando hay firma
  configurada.

Un certificado autofirmado no sirve: SmartScreen lo trata igual que un binario sin firma.

## Instalación silenciosa

```powershell
& ".\Koda FX_0.1.0_x64-setup.exe" /S          # instala para el usuario actual
& "$env:LOCALAPPDATA\Koda FX\uninstall.exe" /S # desinstala (conserva los datos)
```

## Koda FX Setup (instalador con la marca)

`tools/setup` es una app Tauri 2 pequeña («Koda FX Setup») que lleva dentro el instalador NSIS
anterior y lo maneja en silencio mientras muestra su propia interfaz, con el sistema de diseño de
Koda FX (tokens, primitivas e iconos de `app/src/lib/ui`, traducciones de `app/src/lib/i18n`
bajo `setup.*`). La UI vive en `app/src/setup` y se compila con `vite.setup.config.js` a
`app/build-setup`; no es una copia del sistema de diseño, lo importa por el alias `$lib`.

**Por qué así:** el NSIS de Tauri ya resuelve bien copiar archivos, accesos directos, la entrada
de «Aplicaciones instaladas», el desinstalador y las actualizaciones; rehacerlo sería más
riesgo. Una interfaz propia sobre NSIS (plantilla personalizada o nsDialogs) no puede parecerse
a la app. La app Tauri sí, y WebView2 ya es requisito de Koda FX.

### Pantallas

- **Bienvenida:** Koda (el icono con cara, animado), frase de presentación, tres funciones.
  «¡Vamos!» instala con los valores predeterminados; «Opciones» abre la siguiente.
- **Opciones:** carpeta (`%LOCALAPPDATA%\Koda FX` por defecto; «Cambiar…» añade `\Koda FX`
  a la carpeta elegida), acceso directo en el escritorio (activado) e «Iniciar con Windows»
  (apagado, igual que en la app).
- **Progreso:** pasos con nombre y barra (el avance de la copia se estima por el tamaño del
  `koda-fx.exe` que escribe NSIS frente al tamaño esperado, guardado al compilar).
- **Listo:** «Abrir Koda FX» (se lanza sin elevación; si el setup se ejecutó como
  administrador, lo lanza el Explorador) y la nota de que la app revisará lo que necesita
  (VB-Cable, micrófono) en su primer arranque.
- **Mantenimiento** (si ya está instalado): actualizar (versión más nueva), reparar (la misma),
  instalar una anterior (con aviso), abrir Koda FX o desinstalar (conservar o borrar datos).

Idioma: el de la interfaz de Windows (`GetUserDefaultUILanguage`: español → `es`, si no `en`),
con selector EN/ES en la barra de título.

### Cómo maneja NSIS

| Caso | Qué hace |
|---|---|
| Instalar, actualizar, reparar | `"<NSIS>" /S /D=<carpeta>` (`/D=` va sin comillas y al final, por eso se pasa en bruto). En actualizaciones y reparaciones la carpeta es la de la instalación existente |
| Accesos directos | No se usa `/NS` porque también omite el del menú Inicio. NSIS en modo silencioso crea los dos; después el setup borra el del escritorio si no se quiere (en instalaciones nuevas, según la casilla; en actualizaciones o reparaciones se respeta si existía) |
| Iniciar con Windows | Se deja a la app: el setup escribe `%APPDATA%\KodaFX\setup-handoff.json` (`{"launch_at_login": true}`) y la app lo aplica y lo borra al arrancar (`installer_handoff.rs`). Solo se entrega el «sí»: un «no» no pisa el ajuste guardado de una instalación anterior |
| Koda FX abierto | NSIS silencioso lo cerraría a la fuerza. El setup lo detecta antes (proceso con la ruta exacta de la instalación) y ofrece cerrarlo: lanza `koda-fx.exe --quit`, que la instancia única reenvía a la abierta y esta sale guardando (`window::quit`). Si en 10 s no cerró: reintentar o forzar cierre (con aviso) |
| Cancelar o cerrar durante la instalación | Solo en instalaciones nuevas, con confirmación: se detiene NSIS y se deshace (desinstalador en el sitio si ya se había escrito; si no, se borran los archivos conocidos y la carpeta si queda vacía). Una actualización o reparación no se puede detener a medias: dura segundos y el botón de cerrar queda desactivado |
| Versión anterior | Aviso antes de instalar (`allowDowngrades` de Tauri es `true`, NSIS no lo impediría) |
| Desinstalar | `uninstall.exe /S _?=<carpeta>` (en el sitio, para poder esperarlo); luego el setup borra `uninstall.exe` y la carpeta vacía. «Borrar mis datos» borra lo mismo que el hook del NSIS con la casilla marcada (`%APPDATA%\KodaFX`, `%APPDATA%\FifineStudio`, las carpetas `com.morphy.kodafx` y la clave `HKCU\Software\Morphy137\Koda FX`), porque la desinstalación silenciosa ignora esa casilla |
| Errores | Carpeta no válida, sin espacio o sin permiso de escritura (se comprueban antes de empezar, con un archivo de prueba), código de salida de NSIS distinto de 0, tiempo agotado o instalación que no se verifica (versión en el registro): pantalla de error con Reintentar, Abrir el registro y Cerrar |
| Sin WebView2 | `main()` lo comprueba en el registro antes de crear ninguna ventana; si falta, ejecuta el NSIS clásico con su interfaz (que instala WebView2 con el bootstrapper) y espera. `"Koda FX Setup x.y.z.exe" --classic` fuerza ese camino |

Sin red (salvo el bootstrapper de WebView2 del NSIS clásico) y sin elevación: todo es por
usuario. El perfil de WebView2 del setup va a `%TEMP%\KodaFXSetup-webview` y el NSIS extraído a
`%TEMP%\KodaFXSetup-<pid>` (se borra al terminar).

**Registro:** `%LOCALAPPDATA%\KodaFX\logs\setup.log` (se añade a cada ejecución; una
desinstalación no lo borra). Si esa carpeta no se puede crear, `%TEMP%\KodaFX-setup.log`.

### Desarrollo

```powershell
# Desde app/: UI del setup con datos simulados en el navegador (http://127.0.0.1:1431,
# ?mock=maintenance o ?mock=fail)
npm run dev:setup
# Desde la raíz, con el servidor anterior abierto: la ventana real (sin carga útil, muestra el
# error «sin instalador» salvo que se defina KODA_SETUP_PAYLOAD)
cargo run -p koda-fx-setup
```
