; Poo installs per user under %LOCALAPPDATA%\Programs\Poo. Tauri's NSIS default for
; currentUser is %LOCALAPPDATA%\Poo, but the bundled CLI only refuses self-update when
; its path contains \Programs\Poo\ (ADR-008), so the hook moves the install there and
; keeps the uninstaller pointed at the same directory.
; Limitation: Tauri's NSIS template always shows the directory page, so a custom directory
; chosen there is overridden here. Tauri v2 has no option to hide that page short of a custom
; template; the installer silently ignores the choice and installs to Programs\Poo. The old
; default directory is removed only when empty (RMDir without /r), never with files in it.

!macro NSIS_HOOK_PREINSTALL
  StrCpy $INSTDIR "$LOCALAPPDATA\Programs\Poo"
  SetOutPath $INSTDIR
  ; Remove the empty directory created by the template's initial SetOutPath.
  RMDir "$LOCALAPPDATA\${PRODUCTNAME}"
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  StrCpy $INSTDIR "$LOCALAPPDATA\Programs\Poo"
  ; Remove only the PATH entry the app added for its bundled CLI.
  ExecWait '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File "$INSTDIR\remove-terminal-path.ps1"' $0
!macroend
