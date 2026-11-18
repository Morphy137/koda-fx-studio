# Koda FX

Software personal de voz para **cualquier micrófono** (el **Fifine K688** es el micrófono de referencia, con un perfil propio opcional): limpieza de voz, cambiador de voz (clásico e IA), soundboard, compartir pantalla con audio sin eco ("Stream Safe") y control del hardware.

> Uso personal. Windows 10 2004+ / Windows 11 x64.

## Estructura
```
crates/
  dsp/            Bloques DSP en tiempo real (filtros, dinámica, medidores)
  audio-engine/   WASAPI, hilo de audio en tiempo real, grafo de procesamiento
  voice-fx/       Efectos de voz: pitch, formantes, robot, vocoder, reverb, IA
  routing/        Loopback por proceso, enrutamiento por app, Stream Safe
  mic-device/     Hardware del micrófono activo; módulo `k688` para el Fifine K688
  core-service/   Orquestación, presets, ajustes, API para la UI
app/              Tauri 2 + SvelteKit (UI)
  src/lib/i18n/   Traducciones (en, es)
docs/             Propuesta, roadmap, ADRs, protocolo del K688
tools/            Scripts de ingeniería inversa y diagnóstico
```

## Requisitos
- Rust stable (MSVC) + Visual Studio Build Tools 2022
- Node.js 20.19+ o 22.12+
- WebView2 (incluido en Windows 11)
- [VB-Cable](https://vb-audio.com/Cable/) (desde la Fase 0)

No requiere ni usa Elgato Wave Link: la app lo reemplaza.

## Desarrollo
```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cd app
npm install
npm run tauri dev
```

## Documentación
- [Propuesta](docs/proposal.md)
- [Roadmap a la 1.0](docs/roadmap.md)
- [Decisiones de arquitectura](docs/adr/)
- [Protocolo del K688](docs/protocol-k688.md)
