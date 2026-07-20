; DEMusic NSIS hooks
; Tauri creates the Start Menu shortcut. These hooks add and remove
; a desktop shortcut for the current Windows user.

!macro NSIS_HOOK_POSTINSTALL
  CreateShortCut "$DESKTOP\DEMusic.lnk" "$INSTDIR\demusic.exe" "" "$INSTDIR\demusic.exe" 0
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  Delete "$DESKTOP\DEMusic.lnk"
!macroend
