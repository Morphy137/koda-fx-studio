# Referencia de atajos de teclado — Koda FX

Koda FX distingue dos tipos de atajos:

1. **Atajos globales del sistema:** se registran en Windows (`tauri-plugin-global-shortcut`) y funcionan en cualquier momento, incluso con la ventana minimizada, oculta en la bandeja del sistema o mientras usas un juego u otra aplicación a pantalla completa. Se configuran desde **Ajustes → Atajos** (y en **Sonidos** para cada clip del tablero).
2. **Atajos dentro de la aplicación:** solo actúan cuando la ventana de Koda FX tiene el foco y permiten navegar rápido y silenciar sin ocupar combinaciones globales del sistema operativo.

> [!NOTE]
> Las asignaciones globales se guardan en `settings.json` (clave `shortcuts`) y los atajos individuales de cada clip en `soundboard.json`. Los cambios se aplican en caliente sin reiniciar el motor de audio.

---

## 1. Valores predeterminados

Al iniciar por primera vez (o al restablecer los atajos en **Ajustes → Atajos**), solo las cuatro acciones originales de Voice FX tienen combinación asignada; todas las demás quedan sin asignar (`null` o mapas vacíos) para no invadir combinaciones globales de otras aplicaciones.

| Acción | Clave JSON | Atajo por defecto | Comportamiento |
|---|---|---|---|
| Personaje anterior | `prev_character` | `Ctrl+Shift+F9` | Pulsación única |
| Siguiente personaje | `next_character` | `Ctrl+Shift+F10` | Pulsación única |
| Activar / desactivar FX | `toggle_fx` | `Ctrl+Shift+F11` | Pulsación única |
| Mantener para activar FX | `hold_fx` | `Ctrl+Shift+F12` | Mantener presionado |

---

## 2. Atajos globales por categoría

### 2.1 Audio y motor

Controlan el ciclo de vida del motor, los dos niveles de silencio (software y hardware) y los modos de escucha.

| Acción | Clave JSON | Qué hace | Eventos emitidos |
|---|---|---|---|
| Iniciar / detener motor | `toggle_engine` | Inicia el motor si está detenido; lo detiene si está en marcha. | `audio://snapshot`, bandeja |
| Silenciar / activar micro (app) | `toggle_mute` | Alterna el mute por software de la aplicación (hacia el cable y monitoreo). | `audio://snapshot`, bandeja |
| Silenciar / activar micro (hardware) | `toggle_hw_mute` | Alterna el silencio del micrófono activo en Windows (`IAudioEndpointVolume`). | `mic-hardware://changed` |
| Escuchar mi voz (monitoreo) | `toggle_monitor` | Activa o desactiva la monitorización de voz en tus auriculares. | `audio://snapshot`, bandeja |
| Modo transmisión | `toggle_stream_mode` | Alterna el Modo transmisión (silencia el monitoreo solo en la sesión actual). | `audio://snapshot`, `stream-safe://snapshot`, bandeja |

### 2.2 Preajustes de voz

Permiten recorrer o activar directamente perfiles completos de la cadena de voz (excluyendo `input_gain` y los módulos `fx_*`).

| Objetivo | Ubicación en JSON | Qué hace |
|---|---|---|
| Siguiente preajuste | `next_preset` | Pasa al siguiente preajuste visible en orden de lista (integrados visibles y luego propios), volviendo al primero al llegar al final. |
| Preajuste anterior | `prev_preset` | Retrocede al preajuste anterior, saltando al último cuando estaba en el primero. |
| Preajuste específico | `presets["<id>"]` | Aplica directamente el preajuste indicado (`natural`, `podcast`, `radio`, `gaming`, `warm` o `user:<slug>`). |

### 2.3 Filtros de voz

Cada módulo con interruptor (`<id>.enabled`) de la cadena principal de voz puede alternarse de forma independiente mediante el mapa dinámico `modules`:

| Módulo | Clave en `modules` | Qué alterna |
|---|---|---|
| Supresión de ruido | `denoise` | `denoise.enabled` |
| Puerta de ruido | `gate` | `gate.enabled` |
| Ecualizador | `eq` | `eq.enabled` |
| Compresor | `compressor` | `compressor.enabled` |
| Eliminador de sibilancia | `deesser` | `deesser.enabled` |
| Saturación | `saturation` | `saturation.enabled` |
| Limitador | `limiter` | `limiter.enabled` |

> [!NOTE]
> `input_gain` y `output_gain` son etapas fijas sin parámetro `.enabled`, por lo que no admiten atajos de activación/desactivación.

### 2.4 Efectos de voz y personajes

Controlan el bloque maestro de efectos, la comunicación tipo radio y los personajes de voz.

| Acción / Objetivo | Ubicación en JSON | Qué hace |
|---|---|---|
| Activar / desactivar efectos | `toggle_fx` | Alterna el interruptor maestro `fx_enabled` sin modificar el personaje ni los submódulos `fx_*`. |
| Mantener para efectos | `hold_fx` | Activa `fx_enabled` mientras la tecla está abajo y restaura el estado previo al soltarla. |
| Siguiente personaje | `next_character` | Avanza al siguiente personaje visible (integrados + propios) con salto circular. |
| Personaje anterior | `prev_character` | Retrocede al personaje visible anterior con salto circular. |
| Push-to-Talk de radio | `radio_ptt` | Reproduce el pitido de inicio al pulsar y el pitido de fin al soltar cuando el motor está en marcha. |
| Personaje específico | `characters["<id>"]` | Aplica el personaje indicado (`high`, `robot`, `user:<slug>`, etc.). Si ya estaba activo y no es `none`, vuelve a voz limpia (`none`). |

### 2.5 Módulos FX individuales

Al igual que los filtros de voz, cada módulo de efectos puede encenderse o apagarse por separado desde el mapa `modules`:

| Módulo FX | Clave en `modules` | Parámetro alternado |
|---|---|---|
| Auto-Tune | `fx_autotune` | `fx_autotune.enabled` |
| Tono y formante | `fx_pitch` | `fx_pitch.enabled` |
| Vocoder | `fx_vocoder` | `fx_vocoder.enabled` |
| Modulador en anillo | `fx_ringmod` | `fx_ringmod.enabled` |
| Reductor de bits | `fx_bitcrusher` | `fx_bitcrusher.enabled` |
| Radio / Walkie | `fx_radio` | `fx_radio.enabled` |
| Retardo / Eco | `fx_delay` | `fx_delay.enabled` |
| Reverberación | `fx_reverb` | `fx_reverb.enabled` |
| Reverb de convolución | `fx_ir_reverb` | `fx_ir_reverb.enabled` |

### 2.6 Tablero de sonidos (Soundboard)

| Acción / Objetivo | Ubicación | Qué hace |
|---|---|---|
| Detener todos los sonidos | `settings.json` → `shortcuts.stop_all_sounds` | Detiene con un fundido rápido todos los sonidos que estén sonando. |
| Disparar un sonido | `soundboard.json` (campo `shortcut` del sonido) | Dispara el clip según su modo configurado (`one_shot`, `loop` o `toggle`). |

---

## 3. Comportamiento: pulsar vs mantener

### Acciones de pulsación única y alternancia
Todas las acciones de alternancia y disparo único (`toggle_*`, `next_*`, `prev_*`, `stop_all_sounds`, `modules`, `presets`, `characters` y sonidos individuales) se ejecutan **una sola vez por pulsación**. El runtime de atajos mantiene un registro de teclas presionadas (`held_hotkeys`) para ignorar las repeticiones automáticas del teclado en Windows mientras mantienes la tecla bajada.

### Mantener efectos (`hold_fx`)
1. **Al pulsar:** consulta el estado actual de `fx_enabled`.
   - Si estaba desactivado, lo enciende y anota que debe apagarlo al soltar.
   - Si ya estaba encendido, lo deja encendido y anota que debe mantenerse encendido al soltar.
2. **Mientras se mantiene:** las repeticiones del sistema operativo se ignoran. Si durante la pulsación cambias `fx_enabled` con `toggle_fx`, la liberación igualmente restaura el estado original previo a la pulsación.
3. **Al soltar:** devuelve `fx_enabled` al estado anterior a la pulsación.
4. **Reaplicación o cierre:** si se actualizan los atajos o se cierra Koda FX con la tecla todavía pulsada, se restaura automáticamente el estado previo antes de desregistrar los atajos.

### Push-to-Talk de radio (`radio_ptt`)
1. **Al pulsar:** dispara una única vez `trigger_radio_ptt_start` (pitido de entrada). Las repeticiones mientras mantienes la tecla se ignoran.
2. **Al soltar:** dispara una única vez `trigger_radio_ptt_end` (pitido de salida). Las liberaciones sueltas sin pulsación previa se ignoran.
3. **Reaplicación o cierre:** si se re-registran los atajos o se cierra la aplicación con la tecla mantenida, se ejecuta la liberación (`trigger_radio_ptt_end`) automáticamente.

---

## 4. Validación, conflictos y avisos del sistema

### Reglas de formato (`audio.invalid_shortcut`)
- Las cadenas se recortan y normalizan en torno a `+` (por ejemplo, `" Ctrl+Alt+G "` → `"Ctrl+Alt+G"`).
- No se aceptan cadenas vacías (usa `null` en acciones principales o elimina la clave en mapas dinámicos para desasignar), ni tokens vacíos, espacios internos, caracteres de control o longitudes superiores a 64 caracteres.
- Toda combinación debe terminar en una tecla principal (no en un modificador aislado como `Ctrl+Shift`).
- En `modules`, `presets` y `characters` no se permiten identificadores de destino vacíos ni con caracteres de control.

### Detección de conflictos (`audio.invalid_shortcut` / `audio.shortcut_conflict`)
- Las combinaciones se comparan en forma canónica, ignorando mayúsculas y el orden de modificadores (`Control`, `CommandOrControl` y `CmdOrCtrl` equivalen a `Ctrl`; por ejemplo, `Shift+Control+F11` colisiona con `Ctrl+Shift+F11`).
- **Dentro de `ShortcutBindings`:** no puede repetirse ningún acelerador entre las 13 acciones principales ni entre los mapas `modules`, `presets` y `characters` (`audio.invalid_shortcut`).
- **Con el tablero de sonidos:** ninguna acción global ni objetivo dinámico puede usar un acelerador ya asignado a un sonido, y ningún sonido puede usar un acelerador ocupado por un atajo global (`audio.shortcut_conflict`).

### Avisos de registro en Windows (`ShortcutsState.warnings`)
Aunque la validación interna pase, Windows puede rechazar el registro global de un atajo (por ejemplo, si otro programa ya lo tiene reservado). En ese caso, Koda FX **conserva la configuración** sin abortar el guardado ni bloquear el resto de atajos, y publica el motivo por clave en `warnings`:

| Tipo de objetivo | Clave en `warnings` | Ejemplo |
|---|---|---|
| Acción principal | `<action>` | `toggle_fx`, `radio_ptt`, `stop_all_sounds` |
| Módulo (filtro o FX) | `module:<id>` | `module:gate`, `module:fx_autotune` |
| Preajuste | `preset:<id>` | `preset:podcast`, `preset:user:mi-voz` |
| Personaje | `character:<id>` | `character:robot`, `character:user:mi-voz` |
| Sonido del tablero | `sound:<id>` | `sound:snd-1` |

> [!TIP]
> Si cargas un `settings.json` antiguo o editado a mano con entradas inválidas o duplicadas, el analizador tolerante conserva las combinaciones válidas, aplica los valores por defecto en campos dañados y limpia los conflictos posteriores para que la aplicación arranque sin errores.

---

## 5. Atajos integrados dentro de la aplicación

Estos atajos funcionan únicamente cuando la ventana principal está enfocada (requieren `Ctrl` sin `Alt` ni `Shift`, y también aceptan `Cmd`/`Meta`):

| Atajo | Acción |
|---|---|
| `Ctrl+M` | Silenciar o activar el micrófono por software |
| `Ctrl+B` | Plegar o expandir la barra lateral |
| `Ctrl+1` | Ir a **Inicio** (`/`) |
| `Ctrl+2` | Ir a **Voz** (`/voice`) |
| `Ctrl+3` | Ir a **Efectos** (`/effects`) |
| `Ctrl+4` | Ir a **Sonidos** (`/soundboard`) |
| `Ctrl+5` | Ir a **Stream Safe** (`/mixer`) |
| `Ctrl+6` | Ir a **Dispositivo** (`/device`) |
| `Ctrl+7` | Ir a **Ajustes** (`/settings`) |

> [!NOTE]
> Mientras estás grabando un nuevo atajo global en **Ajustes → Atajos** o en **Sonidos**, la captura intercepta la pulsación antes que los atajos de ventana para que puedas asignar combinaciones libremente (`Esc` o `Tab` cancelan la grabación, `Backspace` o `Delete` la limpian).
