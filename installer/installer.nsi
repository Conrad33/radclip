Unicode true
!include "MUI2.nsh"

!define APP "RadClip"
; CI passes the version (makensis -DVERSION=...); this is the fallback for local builds
!ifndef VERSION
  !define VERSION "1.0.0"
!endif
; a pull request's test build adds where it's from (CI passes both)
!ifndef SUFFIX
  !define SUFFIX ""
!endif
!ifdef LABEL
  !define SHOWN_VERSION "${VERSION} (${LABEL})"
!else
  !define SHOWN_VERSION "${VERSION}"
!endif
!define EXE "RadClip.exe"
!define PROGID "RadClip.Video"
!define UNKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\RadClip"

Name "${APP}"
OutFile "RadClip-Setup-${VERSION}${SUFFIX}.exe"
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
  WriteRegStr HKCU "Software\RadClip\Capabilities\FileAssociations" ".${EXT}" "${PROGID}"
!macroend


!macro Unassoc EXT
  DeleteRegValue HKCU "Software\Classes\.${EXT}\OpenWithProgids" "${PROGID}"
!macroend

Section
  nsExec::Exec 'taskkill /F /IM "${EXE}"'
  ; also end this app's own ffmpeg (only the copy in the install folder) so it can be replaced
  nsExec::Exec `powershell -NoProfile -NonInteractive -Command "Get-Process ffmpeg -EA 0 | ? Path -eq '$INSTDIR\ffmpeg.exe' | Stop-Process -Force"`
  Sleep 400

  SetOutPath "$INSTDIR"
  File "${EXE}"
  File "radclip-av.dll"
  File "ffmpeg.exe"
  File "LICENSE.txt"
  File "THIRD-PARTY-NOTICES.txt"
  File "COPYING.GPLv3.txt"
  File "COPYING.LGPLv2.1.txt"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\${APP}.lnk" "$INSTDIR\${EXE}"

  WriteRegStr HKCU "Software\Classes\${PROGID}" "" "Video file"
  WriteRegStr HKCU "Software\Classes\${PROGID}\DefaultIcon" "" '"$INSTDIR\${EXE}",0'
  WriteRegStr HKCU "Software\Classes\${PROGID}\shell\open\command" "" '"$INSTDIR\${EXE}" "%1"'

  WriteRegStr HKCU "Software\Classes\Applications\${EXE}" "FriendlyAppName" "${APP}"
  WriteRegStr HKCU "Software\Classes\Applications\${EXE}\shell\open\command" "" '"$INSTDIR\${EXE}" "%1"'

  WriteRegStr HKCU "Software\RadClip\Capabilities" "ApplicationName" "${APP}"
  WriteRegStr HKCU "Software\RadClip\Capabilities" "ApplicationDescription" "Video player"
  WriteRegStr HKCU "Software\RegisteredApplications" "${APP}" "Software\RadClip\Capabilities"

  !insertmacro Assoc mp4
  !insertmacro Assoc m4v
  !insertmacro Assoc mkv
  !insertmacro Assoc webm
  !insertmacro Assoc mov
  !insertmacro Assoc ogv

  WriteRegStr HKCU "${UNKEY}" "DisplayName" "${APP}"
  WriteRegStr HKCU "${UNKEY}" "DisplayVersion" "${SHOWN_VERSION}"
  WriteRegStr HKCU "${UNKEY}" "DisplayIcon" '"$INSTDIR\${EXE}",0'
  WriteRegStr HKCU "${UNKEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNKEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${UNKEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNKEY}" "NoRepair" 1
  WriteRegDWORD HKCU "${UNKEY}" "EstimatedSize" 41000

  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
SectionEnd

; an update runs this installer silently (/S): start the new version when it's done
Function .onInstSuccess
  IfSilent 0 +2
  Exec '"$INSTDIR\${EXE}"'
FunctionEnd

Section "Uninstall"
  RMDir /r "$LOCALAPPDATA\RadClip\thumbs"
  Delete "$LOCALAPPDATA\RadClip\settings.json"
  Delete "$LOCALAPPDATA\RadClip\startup.txt"
  RMDir "$LOCALAPPDATA\RadClip"
  nsExec::Exec 'taskkill /F /IM "${EXE}"'
  ; also end this app's own ffmpeg (only the copy in the install folder) so it can be replaced
  nsExec::Exec `powershell -NoProfile -NonInteractive -Command "Get-Process ffmpeg -EA 0 | ? Path -eq '$INSTDIR\ffmpeg.exe' | Stop-Process -Force"`
  Sleep 400

  Delete "$INSTDIR\${EXE}"
  Delete "$INSTDIR\WebView2Loader.dll" ; installed by older versions
  Delete "$INSTDIR\radclip-av.dll"
  Delete "$INSTDIR\ffmpeg.exe"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\THIRD-PARTY-NOTICES.txt"
  Delete "$INSTDIR\COPYING.GPLv3.txt"
  Delete "$INSTDIR\COPYING.LGPLv2.1.txt"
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
  DeleteRegKey HKCU "Software\RadClip"
  DeleteRegValue HKCU "Software\RegisteredApplications" "${APP}"
  DeleteRegKey HKCU "${UNKEY}"

  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
SectionEnd
