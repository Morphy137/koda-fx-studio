; Koda FX hooks for the Tauri NSIS template.
;
; The app keeps its settings, presets and impulse responses in %APPDATA%\KodaFX (older builds:
; %APPDATA%\FifineStudio), not in the identifier folder that Tauri's "Delete the application
; data" checkbox removes. Remove them too, but only when the user ticked that box and this is a
; real uninstall, not the silent uninstall an update runs.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    RMDir /r "$APPDATA\KodaFX"
    RMDir /r "$APPDATA\FifineStudio"
  ${EndIf}
!macroend
