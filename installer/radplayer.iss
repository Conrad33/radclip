; RadPlayer's installer (Inno Setup 6.6 or later). One click: it installs for this user, without admin
; rights, then starts RadPlayer. The updater runs it with /VERYSILENT, and RadPlayer starts the same way.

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
#define APP "RadPlayer"
#define EXE "RadPlayer.exe"
#define PROGID "RadPlayer.Video"
#define AUDIO_PROGID "RadPlayer.Audio"
; RadClip's, before 1.3.0: Windows' default for a type can still name it
#define OLD_PROGID "RadClip.Video"
; the DLL Explorer asks for thumbnails of recordings: its id (thumbs/src/lib.rs), and Windows' for a thumbnail
; provider. A { in the script's own values is written twice
#define THUMBS "radplayer_thumbs.dll"
#define THUMBS_ID "{{7C1F6A52-3D0E-4B7B-9A55-E2C48B16D9F3}"
#define THUMBNAILS "{{E357FCCD-A995-4576-B01F-234630154E96}"

[Setup]
; from when it was called RadClip: the same id, so an update replaces that install, in its folder
AppId=RadClip
AppName={#APP}
AppVersion={#SHOWN_VERSION}
AppVerName={#APP} {#SHOWN_VERSION}
VersionInfoVersion={#VERSION}
VersionInfoDescription={#APP} Setup
DefaultDirName={autopf}\{#APP}
PrivilegesRequired=lowest
OutputDir=.
OutputBaseFilename=RadPlayer-Setup-{#VERSION}{#SUFFIX}
SetupIconFile=icon.ico
UninstallDisplayIcon={app}\{#EXE}
UninstallDisplayName={#APP}
WizardStyle=modern dynamic
; nothing to choose: straight to installing, and RadPlayer opens when it's done
DisableWelcomePage=yes
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
DisableFinishedPage=yes
; closes RadPlayer, and an export's ffmpeg, if they're running from the install folder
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

[InstallDelete]
; what an install from when it was called RadClip had under that name
Type: files; Name: "{app}\RadClip.exe"
Type: files; Name: "{userprograms}\RadClip.lnk"
; the licence of the FFmpeg DLL up to 1.4.1, which is GPL now
Type: files; Name: "{app}\COPYING.LGPLv2.1.txt"

[Files]
Source: "{#EXE}"; DestDir: "{app}"
; keeps its old name: replacing it is how the update closes a RadClip that's still running
Source: "radclip-av.dll"; DestDir: "{app}"
Source: "{#THUMBS}"; DestDir: "{app}"
Source: "ffmpeg.exe"; DestDir: "{app}"
Source: "LICENSE.txt"; DestDir: "{app}"
Source: "THIRD-PARTY-NOTICES.txt"; DestDir: "{app}"
Source: "COPYING.GPLv3.txt"; DestDir: "{app}"

[Icons]
Name: "{userprograms}\{#APP}"; Filename: "{app}\{#EXE}"

[Registry]
; "Open with" and Default apps: RadPlayer as a video and audio player, without taking over any file type
Root: HKCU; Subkey: "Software\Classes\{#PROGID}"; ValueType: string; ValueData: "Video file"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\{#PROGID}\DefaultIcon"; ValueType: string; ValueData: """{app}\{#EXE}"",0"
Root: HKCU; Subkey: "Software\Classes\{#PROGID}\shell\open\command"; ValueType: string; ValueData: """{app}\{#EXE}"" ""%1"""
Root: HKCU; Subkey: "Software\Classes\{#AUDIO_PROGID}"; ValueType: string; ValueData: "Audio file"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\{#AUDIO_PROGID}\DefaultIcon"; ValueType: string; ValueData: """{app}\{#EXE}"",0"
Root: HKCU; Subkey: "Software\Classes\{#AUDIO_PROGID}\shell\open\command"; ValueType: string; ValueData: """{app}\{#EXE}"" ""%1"""
; a type whose default was RadClip still names its ProgID, and only the user can change a default, so
; it opens RadPlayer too; it's in no Open with list or Default apps, so RadPlayer isn't listed twice
Root: HKCU; Subkey: "Software\Classes\{#OLD_PROGID}"; ValueType: string; ValueData: "Video file"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\{#OLD_PROGID}\DefaultIcon"; ValueType: string; ValueData: """{app}\{#EXE}"",0"
Root: HKCU; Subkey: "Software\Classes\{#OLD_PROGID}\shell\open\command"; ValueType: string; ValueData: """{app}\{#EXE}"" ""%1"""
Root: HKCU; Subkey: "Software\Classes\Applications\{#EXE}"; ValueType: string; ValueName: "FriendlyAppName"; ValueData: "{#APP}"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\{#EXE}\shell\open\command"; ValueType: string; ValueData: """{app}\{#EXE}"" ""%1"""
; the key itself, which only holds Capabilities
Root: HKCU; Subkey: "Software\RadPlayer"; Flags: uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\RadPlayer\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "{#APP}"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\RadPlayer\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Video and audio player"
Root: HKCU; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "{#APP}"; ValueData: "Software\RadPlayer\Capabilities"; Flags: uninsdeletevalue
; thumbnails of recordings in Explorer. CLSID is one of the keys 32-bit programs, like this installer, have their own
; copy of: HKCU64 is the one Explorer reads
Root: HKCU64; Subkey: "Software\Classes\CLSID\{#THUMBS_ID}"; ValueType: string; ValueData: "RadPlayer thumbnails"; Flags: uninsdeletekey
Root: HKCU64; Subkey: "Software\Classes\CLSID\{#THUMBS_ID}\InprocServer32"; ValueType: string; ValueData: "{app}\{#THUMBS}"
Root: HKCU64; Subkey: "Software\Classes\CLSID\{#THUMBS_ID}\InprocServer32"; ValueType: string; ValueName: "ThreadingModel"; ValueData: "Apartment"
Root: HKCU; Subkey: "Software\Classes\.e4d\ShellEx"; Flags: uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\Classes\.e4d\ShellEx\{#THUMBNAILS}"; ValueType: string; ValueData: "{#THUMBS_ID}"; Flags: uninsdeletekey
; each video and audio type (src/folder.rs): RadPlayer in its "Open with" list, and in Default apps
#define Assoc(str Ext, str Prog) \
  'Root: HKCU; Subkey: "Software\Classes\.' + Ext + '\OpenWithProgids"; ValueType: string; ValueName: "' + Prog + '"; ValueData: ""; Flags: uninsdeletevalue' + NewLine + \
  'Root: HKCU; Subkey: "Software\Classes\Applications\' + EXE + '\SupportedTypes"; ValueType: string; ValueName: ".' + Ext + '"; ValueData: ""' + NewLine + \
  'Root: HKCU; Subkey: "Software\RadPlayer\Capabilities\FileAssociations"; ValueType: string; ValueName: ".' + Ext + '"; ValueData: "' + Prog + '"'
#emit Assoc("mp4", PROGID)
#emit Assoc("m4v", PROGID)
#emit Assoc("mkv", PROGID)
#emit Assoc("webm", PROGID)
#emit Assoc("mov", PROGID)
#emit Assoc("ogv", PROGID)
#emit Assoc("avi", PROGID)
#emit Assoc("ts", PROGID)
#emit Assoc("m2ts", PROGID)
#emit Assoc("mts", PROGID)
#emit Assoc("flv", PROGID)
#emit Assoc("3gp", PROGID)
#emit Assoc("mpg", PROGID)
#emit Assoc("mpeg", PROGID)
#emit Assoc("vob", PROGID)
#emit Assoc("wmv", PROGID)
#emit Assoc("asf", PROGID)
#emit Assoc("e4d", PROGID)
#emit Assoc("mp3", AUDIO_PROGID)
#emit Assoc("m4a", AUDIO_PROGID)
#emit Assoc("aac", AUDIO_PROGID)
#emit Assoc("flac", AUDIO_PROGID)
#emit Assoc("wav", AUDIO_PROGID)
#emit Assoc("ogg", AUDIO_PROGID)
#emit Assoc("oga", AUDIO_PROGID)
#emit Assoc("opus", AUDIO_PROGID)
#emit Assoc("wma", AUDIO_PROGID)
#emit Assoc("mka", AUDIO_PROGID)
#emit Assoc("aiff", AUDIO_PROGID)
#emit Assoc("aif", AUDIO_PROGID)
#emit Assoc("wv", AUDIO_PROGID)
#emit Assoc("ape", AUDIO_PROGID)
#emit Assoc("dts", AUDIO_PROGID)

[Run]
Filename: "{app}\{#EXE}"; Flags: nowait

[Code]
procedure ForgetOldType(Ext: String);
begin
  RegDeleteValue(HKCU, 'Software\Classes\.' + Ext + '\OpenWithProgids', '{#OLD_PROGID}');
end;

// an install from when it was called RadClip: its file types and Default apps entry go before
// RadPlayer's are written (its ProgID is written again, opening RadPlayer)
procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep <> ssInstall then
    Exit;
  RegDeleteKeyIncludingSubkeys(HKCU, 'Software\Classes\{#OLD_PROGID}');
  RegDeleteKeyIncludingSubkeys(HKCU, 'Software\Classes\Applications\RadClip.exe');
  RegDeleteKeyIncludingSubkeys(HKCU, 'Software\RadClip');
  RegDeleteValue(HKCU, 'Software\RegisteredApplications', 'RadClip');
  ForgetOldType('mp4');
  ForgetOldType('m4v');
  ForgetOldType('mkv');
  ForgetOldType('webm');
  ForgetOldType('mov');
  ForgetOldType('ogv');
end;

[UninstallDelete]
; settings, thumbnails and the game files downloaded for recordings; crash logs stay, in case the
; uninstall was because of a crash
Type: filesandordirs; Name: "{localappdata}\RadPlayer\thumbs"
Type: filesandordirs; Name: "{localappdata}\RadPlayer\game"
Type: files; Name: "{localappdata}\RadPlayer\settings.json"
Type: files; Name: "{localappdata}\RadPlayer\startup.txt"
Type: dirifempty; Name: "{localappdata}\RadPlayer"
