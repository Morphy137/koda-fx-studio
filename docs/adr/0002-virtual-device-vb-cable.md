# ADR 0002 — Dispositivos virtuales: VB-Cable (sin driver propio)

- **Estado:** Aceptada (2026-11-04)

## Contexto
Para que Discord, OBS o los juegos vean el micrófono procesado hace falta un endpoint de audio virtual. En Windows eso exige un **driver en modo kernel**.

## Opciones descartadas
- **Driver autofirmado / modo test-signing:** obliga a activar `testsigning` y normalmente a desactivar Secure Boot. Los anticheat a nivel kernel (Vanguard, FACEIT, Ricochet, EAC, BattlEye) lo detectan y no dejan jugar. **Descartado.**
- **Driver con firma de Microsoft (atestación):** requiere un certificado EV, que hoy se emite a organizaciones registradas, no a personas. **Descartado** para uso personal.

## Decisión
- Usar **VB-Cable** (gratis para uso personal, firmado por Microsoft, compatible con anticheat) como "Fifine Voice". Su entrada es la salida del motor; su salida (`CABLE Output`) es el micrófono que se elige en Discord.
- La app detecta VB-Cable, guía su instalación y **renombra el endpoint** visible ("Fifine Voice") con la descripción de dispositivo de Windows (sin tocar el driver).
- Si se necesita un segundo cable: VB-Cable A+B (por donación) o el *Elgato Virtual Audio* ya instalado.

## Consecuencias
- Dependencia de un tercero, aceptable para uso personal.
- Stream Safe (ver roadmap, Fase 6) se resuelve con **loopback por proceso** y monitoreo fuera de la salida principal, sin necesitar dispositivos virtuales extra.
