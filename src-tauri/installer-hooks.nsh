; PlayBox: register in Windows "Open with" lists for media files.
!define MUI_UNICON "${__FILEDIR__}/icons/icon.ico"
!macro PB_EXT ext kind
  WriteRegStr HKCU "Software\Classes\.${ext}\OpenWithProgids" "PlayBox ${kind}" ""
  WriteRegStr HKCU "Software\PlayBox\Capabilities\FileAssociations" ".${ext}" "PlayBox ${kind}"
  WriteRegStr HKCU "Software\Classes\Applications\playbox.exe\SupportedTypes" ".${ext}" ""
  WriteRegStr HKCU "Software\Classes\.${ext}\OpenWithList\playbox.exe" "" ""
!macroend

; Point an existing shortcut at the standalone icon file (Explorer can hold a stale
; blank icon for the exe path). Rewriting a shortcut drops its AppUserModelID, which
; the taskbar uses to match it to the running app, so set that again.
!macro PB_SHORTCUT lnk
  ${If} ${FileExists} "${lnk}"
    CreateShortcut "${lnk}" "$INSTDIR\playbox.exe" "" "$INSTDIR\playbox.ico" 0
    !insertmacro SetLnkAppUserModelId "${lnk}"
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  WriteRegStr HKCU "Software\Classes\Applications\playbox.exe" "FriendlyAppName" "PlayBox"
  WriteRegStr HKCU "Software\Classes\Applications\playbox.exe\DefaultIcon" "" "$INSTDIR\playbox.exe,0"
  WriteRegStr HKCU "Software\Classes\Applications\playbox.exe\shell\open" "FriendlyAppName" "PlayBox"
  WriteRegStr HKCU "Software\Classes\Applications\playbox.exe\shell\open\command" "" '"$INSTDIR\playbox.exe" "%1"'
  ; Default apps registration (shows PlayBox in Settings > Apps > Default apps)
  WriteRegStr HKCU "Software\PlayBox\Capabilities" "ApplicationName" "PlayBox"
  WriteRegStr HKCU "Software\PlayBox\Capabilities" "ApplicationDescription" "Fast music and video player"
  WriteRegStr HKCU "Software\PlayBox\Capabilities" "ApplicationIcon" "$INSTDIR\playbox.exe,0"
  WriteRegStr HKCU "Software\RegisteredApplications" "PlayBox" "Software\PlayBox\Capabilities"
  !insertmacro PB_EXT mp3 audio
  !insertmacro PB_EXT flac audio
  !insertmacro PB_EXT m4a audio
  !insertmacro PB_EXT aac audio
  !insertmacro PB_EXT ogg audio
  !insertmacro PB_EXT wav audio
  !insertmacro PB_EXT aiff audio
  !insertmacro PB_EXT mkv video
  !insertmacro PB_EXT mp4 video
  !insertmacro PB_EXT avi video
  !insertmacro PB_EXT mov video
  !insertmacro PB_EXT webm video
  !insertmacro PB_EXT m4v video
  !insertmacro PB_EXT wmv video
  !insertmacro PB_SHORTCUT "$DESKTOP\PlayBox.lnk"
  !insertmacro PB_SHORTCUT "$SMPROGRAMS\PlayBox.lnk"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend

!macro PB_UNEXT ext
  DeleteRegKey HKCU "Software\Classes\.${ext}\OpenWithList\playbox.exe"
  DeleteRegValue HKCU "Software\Classes\.${ext}\OpenWithProgids" "PlayBox audio"
  DeleteRegValue HKCU "Software\Classes\.${ext}\OpenWithProgids" "PlayBox video"
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  DeleteRegKey HKCU "Software\Classes\Applications\playbox.exe"
  DeleteRegKey HKCU "Software\PlayBox"
  DeleteRegValue HKCU "Software\RegisteredApplications" "PlayBox"
  !insertmacro PB_UNEXT mp3
  !insertmacro PB_UNEXT flac
  !insertmacro PB_UNEXT m4a
  !insertmacro PB_UNEXT aac
  !insertmacro PB_UNEXT ogg
  !insertmacro PB_UNEXT wav
  !insertmacro PB_UNEXT aiff
  !insertmacro PB_UNEXT mkv
  !insertmacro PB_UNEXT mp4
  !insertmacro PB_UNEXT avi
  !insertmacro PB_UNEXT mov
  !insertmacro PB_UNEXT webm
  !insertmacro PB_UNEXT m4v
  !insertmacro PB_UNEXT wmv
!macroend
