; Hooks for the NSIS installer Tauri generates (tauri-bundler 2.11 installer.nsi).

; "Excluir dados do aplicativo" also removes what the first run downloaded (~5 GB):
; the program keeps its data in %LOCALAPPDATA%\RobRunTranslator, not under the bundle id
; the stock uninstaller removes. Kept on updates, like the stock code does.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    SetShellVarContext current
    RMDir /r "$LOCALAPPDATA\RobRunTranslator"
  ${EndIf}
!macroend
