; RadClip's installer (Inno Setup 6.6 or later). One click: it installs for this user, without admin
; rights, then starts RadClip. The updater runs it with /VERYSILENT, and RadClip starts the same way.

#if VER < EncodeVer(6, 6, 0)
  #error Inno Setup 6.6 or later is needed, for the dark mode
#endif

; CI passes the version (ISCC /DVERSION=...); this is the fallback for local builds
#ifndef VERSION
  #define VERSION "1.0.0"
#endif
; a test build adds where it's from (CI passes both)
#ifndef SUFFIX
  #define SUFFIX ""
#endif
#ifdef LABEL
  #define SHOWN_VERSION VERSION + " (" + LABEL + ")"
#else
  #define SHOWN_VERSION VERSION
#endif
#define APP "RadClip"
#define EXE "RadClip.exe"
#define PROGID "RadClip.Video"

[Setup]
AppId={#APP}
AppName={#APP}
AppVersion={#SHOWN_VERSION}
AppVerName={#APP} {#SHOWN_VERSION}
VersionInfoVersion={#VERSION}
VersionInfoDescription={#APP} Setup
DefaultDirName={autopf}\{#APP}
PrivilegesRequired=lowest
OutputDir=.
OutputBaseFilename=RadClip-Setup-{#VERSION}{#SUFFIX}
SetupIconFile=icon.ico
UninstallDisplayIcon={app}\{#EXE}
UninstallDisplayName={#APP}
WizardStyle=modern dynamic
; nothing to choose: straight to installing, and RadClip opens when it's done
DisableWelcomePage=yes
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
DisableFinishedPage=yes
; closes RadClip, and an export's ffmpeg, if they're running from the install folder
CloseApplications=force
RestartApplications=no
ChangesAssociations=yes
; pull requests' installers (FAST) are only for trying: quicker to build, a little bigger
#ifdef FAST
Compression=lzma2/fast
#else
Compression=lzma2/ultra64
#endif
SolidCompression=yes

[Files]
Source: "{#EXE}"; DestDir: "{app}"
Source: "radclip-av.dll"; DestDir: "{app}"
Source: "ffmpeg.exe"; DestDir: "{app}"
Source: "LICENSE.txt"; DestDir: "{app}"
Source: "THIRD-PARTY-NOTICES.txt"; DestDir: "{app}"
Source: "COPYING.GPLv3.txt"; DestDir: "{app}"
Source: "COPYING.LGPLv2.1.txt"; DestDir: "{app}"

[Icons]
Name: "{userprograms}\{#APP}"; Filename: "{app}\{#EXE}"

[Registry]
; "Open with" and Default apps: RadClip as a video player, without taking over any file type
Root: HKCU; Subkey: "Software\Classes\{#PROGID}"; ValueType: string; ValueData: "Video file"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\{#PROGID}\DefaultIcon"; ValueType: string; ValueData: """{app}\{#EXE}"",0"
Root: HKCU; Subkey: "Software\Classes\{#PROGID}\shell\open\command"; ValueType: string; ValueData: """{app}\{#EXE}"" ""%1"""
Root: HKCU; Subkey: "Software\Classes\Applications\{#EXE}"; ValueType: string; ValueName: "FriendlyAppName"; ValueData: "{#APP}"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\{#EXE}\shell\open\command"; ValueType: string; ValueData: """{app}\{#EXE}"" ""%1"""
; the key itself, which only holds Capabilities
Root: HKCU; Subkey: "Software\RadClip"; Flags: uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\RadClip\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "{#APP}"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\RadClip\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Video player"
Root: HKCU; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "{#APP}"; ValueData: "Software\RadClip\Capabilities"; Flags: uninsdeletevalue
; each video type: RadClip in its "Open with" list, and in Default apps
#define Assoc(str Ext) \
  'Root: HKCU; Subkey: "Software\Classes\.' + Ext + '\OpenWithProgids"; ValueType: string; ValueName: "' + PROGID + '"; ValueData: ""; Flags: uninsdeletevalue' + NewLine + \
  'Root: HKCU; Subkey: "Software\Classes\Applications\' + EXE + '\SupportedTypes"; ValueType: string; ValueName: ".' + Ext + '"; ValueData: ""' + NewLine + \
  'Root: HKCU; Subkey: "Software\RadClip\Capabilities\FileAssociations"; ValueType: string; ValueName: ".' + Ext + '"; ValueData: "' + PROGID + '"'
#emit Assoc("mp4")
#emit Assoc("m4v")
#emit Assoc("mkv")
#emit Assoc("webm")
#emit Assoc("mov")
#emit Assoc("ogv")

[Run]
Filename: "{app}\{#EXE}"; Flags: nowait

[UninstallDelete]
; settings and thumbnails; crash logs stay, in case the uninstall was because of a crash
Type: filesandordirs; Name: "{localappdata}\RadClip\thumbs"
Type: files; Name: "{localappdata}\RadClip\settings.json"
Type: files; Name: "{localappdata}\RadClip\startup.txt"
Type: dirifempty; Name: "{localappdata}\RadClip"
