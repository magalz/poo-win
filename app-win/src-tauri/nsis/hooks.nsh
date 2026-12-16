; Poo installs per user under %LOCALAPPDATA%\Programs\Poo. Tauri's NSIS default for
; currentUser is %LOCALAPPDATA%\Poo, but the bundled CLI only refuses self-update when
; its path contains \Programs\Poo\ (ADR-008), so the hook moves the install there and
; keeps the uninstaller pointed at the same directory.

!macro NSIS_HOOK_PREINSTALL
  StrCpy $INSTDIR "$LOCALAPPDATA\Programs\Poo"
  SetOutPath $INSTDIR
  ; Remove the empty directory created by the template's initial SetOutPath.
  RMDir "$LOCALAPPDATA\${PRODUCTNAME}"
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  StrCpy $INSTDIR "$LOCALAPPDATA\Programs\Poo"
!macroend
