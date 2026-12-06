Unicode true
!include "MUI2.nsh"

!define APP "Frame Player"
!define VERSION "1.10.3"
!define EXE "Frame Player.exe"
!define PROGID "FramePlayer.Video"
!define UNKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\FramePlayer"

Name "${APP}"
OutFile "Frame-Player-Setup-${VERSION}.exe"
InstallDir "$LOCALAPPDATA\Programs\${APP}"
RequestExecutionLevel user
SetCompressor /SOLID lzma
BrandingText " "

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${APP}"
VIAddVersionKey "FileDescription" "${APP} Setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" " "

!define MUI_ICON "icon.ico"
!define MUI_UNICON "icon.ico"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXE}"
!define MUI_FINISHPAGE_RUN_TEXT "Launch ${APP}"

!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

!macro Assoc EXT
  WriteRegStr HKCU "Software\Classes\.${EXT}\OpenWithProgids" "${PROGID}" ""
  WriteRegStr HKCU "Software\Classes\Applications\${EXE}\SupportedTypes" ".${EXT}" ""
  WriteRegStr HKCU "Software\FramePlayer\Capabilities\FileAssociations" ".${EXT}" "${PROGID}"
!macroend

!macro Unassoc EXT
  DeleteRegValue HKCU "Software\Classes\.${EXT}\OpenWithProgids" "${PROGID}"
!macroend

Section
  nsExec::Exec 'taskkill /F /IM "${EXE}"'
  ; also end this app's own ffmpeg (only the copy in the install folder) so it can be replaced
  nsExec::Exec `powershell -NoProfile -NonInteractive -Command "Get-Process ffmpeg -EA 0 | ? Path -eq '$INSTDIR\ffmpeg.exe' | Stop-Process -Force"`
  Sleep 400
  Sleep 300

  SetOutPath "$INSTDIR"
  File "${EXE}"
  File "WebView2Loader.dll"
  File "ffmpeg.exe"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\${APP}.lnk" "$INSTDIR\${EXE}"

  WriteRegStr HKCU "Software\Classes\${PROGID}" "" "Video file"
  WriteRegStr HKCU "Software\Classes\${PROGID}\DefaultIcon" "" '"$INSTDIR\${EXE}",0'
  WriteRegStr HKCU "Software\Classes\${PROGID}\shell\open\command" "" '"$INSTDIR\${EXE}" "%1"'

  WriteRegStr HKCU "Software\Classes\Applications\${EXE}" "FriendlyAppName" "${APP}"
  WriteRegStr HKCU "Software\Classes\Applications\${EXE}\shell\open\command" "" '"$INSTDIR\${EXE}" "%1"'

  WriteRegStr HKCU "Software\FramePlayer\Capabilities" "ApplicationName" "${APP}"
  WriteRegStr HKCU "Software\FramePlayer\Capabilities" "ApplicationDescription" "Video player"
  WriteRegStr HKCU "Software\RegisteredApplications" "${APP}" "Software\FramePlayer\Capabilities"

  !insertmacro Assoc mp4
  !insertmacro Assoc m4v
  !insertmacro Assoc mkv
  !insertmacro Assoc webm
  !insertmacro Assoc mov
  !insertmacro Assoc ogv

  WriteRegStr HKCU "${UNKEY}" "DisplayName" "${APP}"
  WriteRegStr HKCU "${UNKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNKEY}" "DisplayIcon" '"$INSTDIR\${EXE}",0'
  WriteRegStr HKCU "${UNKEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNKEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${UNKEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNKEY}" "NoRepair" 1
  WriteRegDWORD HKCU "${UNKEY}" "EstimatedSize" 40000

  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
SectionEnd

Section "Uninstall"
  nsExec::Exec 'taskkill /F /IM "${EXE}"'
  ; also end this app's own ffmpeg (only the copy in the install folder) so it can be replaced
  nsExec::Exec `powershell -NoProfile -NonInteractive -Command "Get-Process ffmpeg -EA 0 | ? Path -eq '$INSTDIR\ffmpeg.exe' | Stop-Process -Force"`
  Sleep 400
  Sleep 300

  Delete "$INSTDIR\${EXE}"
  Delete "$INSTDIR\WebView2Loader.dll"
  Delete "$INSTDIR\ffmpeg.exe"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${APP}.lnk"

  !insertmacro Unassoc mp4
  !insertmacro Unassoc m4v
  !insertmacro Unassoc mkv
  !insertmacro Unassoc webm
  !insertmacro Unassoc mov
  !insertmacro Unassoc ogv
  DeleteRegKey HKCU "Software\Classes\${PROGID}"
  DeleteRegKey HKCU "Software\Classes\Applications\${EXE}"
  DeleteRegKey HKCU "Software\FramePlayer"
  DeleteRegValue HKCU "Software\RegisteredApplications" "${APP}"
  DeleteRegKey HKCU "${UNKEY}"

  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
SectionEnd
