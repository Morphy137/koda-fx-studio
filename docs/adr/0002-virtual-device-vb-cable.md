# ADR 0002 — Dispositivos virtuales: VB-Cable (sin driver propio)

- **Estado:** Aceptada (2026-11-04)

## Contexto
Para que Discord, OBS o los juegos vean el micrófono procesado hace falta un endpoint de audio virtual. En Windows eso exige un **driver en modo kernel**.

## Opciones descartadas
- **Driver autofirmado / modo test-signing:** obliga a activar `testsigning` y normalmente a desactivar Secure Boot. Los anticheat a nivel kernel (Vanguard, FACEIT, Ricochet, EAC, BattlEye) lo detectan y no dejan jugar. **Descartado.**
- **Driver con firma de Microsoft (atestación):** requiere un certificado EV, que hoy se emite a organizaciones registradas, no a personas. **Descartado** para uso personal.

## Decisión
- Usar **VB-Cable** (gratis para uso personal, firmado por Microsoft, compatible con anticheat) como "Fifine Voice". Su entrada es la salida del motor; su salida (`CABLE Output`) es el micrófono que se elige en Discord.
- La app detecta VB-Cable, guía su instalación y ofrece **renombrar el endpoint** visible ("Fifine Voice") con la descripción de dispositivo de Windows (sin tocar el driver). El renombrado es opcional: necesita permisos de administrador y se pierde si se reinstala el driver.
- Si se necesita un segundo cable: VB-Cable A+B (por donación), también de VB-Audio.

## Consecuencias
- Dependencia de un tercero, aceptable para uso personal.
- Con un solo cable hay un único dispositivo virtual: el micrófono. La mezcla Stream y el mezclador por app necesitan cables adicionales.

## Actualización (2026-11-11)
- La app escribe en `CABLE Input` en **modo exclusivo** de WASAPI (PCM de 24 bits, 48 kHz, estéreo). Medido en la Fase 0: así Discord no capta la voz al compartir pantalla completa y el retardo interno del cable baja a unos 36 ms. La app es dueña única de `CABLE Input`; quien lee de `CABLE Output` no se ve afectado.
- El ajuste *Max Latency* del panel de VB-Cable se dejó en `3x 512`. No produjo un cambio medible del retardo (medido sin reiniciar el equipo).

## Actualización (2026-11-10)
- **Wave Link se desinstala** y sus dispositivos (*Elgato Virtual Audio*) dejan de ser una alternativa: la app reemplaza a Wave Link y solo depende de drivers de VB-Audio.
- La consecuencia original decía que Stream Safe se resolvía con "monitoreo fuera de la salida principal". Ese supuesto **ya no vale**: no hay audífonos en el jack del K688, así que el monitoreo sale por los audífonos del PC, que son la salida principal. Si Discord captura o no ese audio al compartir pantalla se mide en la Fase 0 (tarea 0.6), y de eso depende que Stream Safe necesite el segundo cable.
