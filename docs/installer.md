# Instalador de Windows — Koda FX

Instalador NSIS generado por el bundler de Tauri 2 (tarea 9.6). Solo Windows 10 2004+ / 11 x64.

## Compilar

```powershell
# Desde app/ (la primera vez: npm ci)
npm run tauri build
```

Salida: `target/release/bundle/nsis/Koda FX_<versión>_x64-setup.exe` (el directorio `target/` es
el de la raíz del workspace). Es el único destino: `bundle.targets` es `["nsis"]`, sin MSI.

Las imágenes del asistente (`app/src-tauri/installer/header.bmp` 150×57 y `sidebar.bmp`
164×314, BMP de 24 bits) se generan a partir de `icons/icon.png` con
`python app/src-tauri/installer/make_images.py` (Pillow). Solo hace falta volver a ejecutarlo si
cambia el icono.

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
Koda FX funciona sin él (monitoreo y procesado), pero no puede enviar la voz a otras apps. El
asistente de primer uso (9.1) lo detectará y enlazará la descarga.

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
