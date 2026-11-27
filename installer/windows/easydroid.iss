; SPDX-License-Identifier: MIT
; Copyright (c) 2026 EasyDroid contributors
;
; Inno Setup 6 script for an alternate/manual Windows package of EasyDroid.
; The primary release artifact is Tauri's NSIS installer; this script exists
; for advanced packaging and for the opt-in translation-layer flow.
;
; Build (from this directory):
;   iscc /DMyAppVersion=0.1.0 /DPayloadDir="..\..\artifacts\windows" easydroid.iss
;
; The payload directory must contain EasyDroid.exe and its resources.
; Proprietary translation binaries are never bundled: the user opts in and the
; downloader fetches them from verified official sources at install time.

#ifndef MyAppVersion
  #define MyAppVersion "0.1.0"
#endif

#ifndef PayloadDir
  #define PayloadDir "..\..\artifacts\windows"
#endif

#define MyAppName "EasyDroid"
#define MyAppPublisher "EasyDroid contributors"
#define MyAppURL "https://github.com/Windy-Xiaofei/easydroid"

[Setup]
AppId={{7A1C5EB4-3D47-4C0F-9F1E-6B2D8A5C4E10}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}/issues
AppUpdatesURL={#MyAppURL}/releases
DefaultDirName={localappdata}\Programs\EasyDroid
DefaultGroupName=EasyDroid
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
LicenseFile=..\..\LICENSE
OutputDir=Output
OutputBaseFilename=EasyDroid-Setup-{#MyAppVersion}
SetupIconFile=..\..\apps\desktop\src-tauri\icons\icon.ico
UninstallDisplayIcon={app}\EasyDroid.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
SetupLogging=yes
UsePreviousAppDir=yes
CloseApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Components]
Name: "core"; Description: "EasyDroid desktop application (required)"; Types: full compact custom; Flags: fixed
Name: "translation"; Description: "Optional ARM translation layer (libhoudini / libndk, downloaded from official sources)"; Types: full

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Additional shortcuts:"; Flags: unchecked

[Files]
Source: "{#PayloadDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "download-translation-layer.ps1"; DestDir: "{app}\installer"; Flags: ignoreversion
#if FileExists(AddBackslash(SourcePath) + "translation-sources.json")
Source: "translation-sources.json"; DestDir: "{app}\installer"; Flags: ignoreversion
#endif
Source: "translation-sources.example.json"; DestDir: "{app}\installer"; Flags: ignoreversion

[Icons]
Name: "{group}\EasyDroid"; Filename: "{app}\EasyDroid.exe"
Name: "{group}\Uninstall EasyDroid"; Filename: "{uninstallexe}"
Name: "{autodesktop}\EasyDroid"; Filename: "{app}\EasyDroid.exe"; Tasks: desktopicon

[Run]
Filename: "powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -File ""{app}\installer\download-translation-layer.ps1"" -AppDir ""{app}"" -SourcesFile ""{app}\installer\translation-sources.json"" -AcceptLicense"; WorkingDir: "{app}\installer"; StatusMsg: "Downloading the optional ARM translation layer from official sources..."; Flags: postinstall runascurrentuser waituntilterminated; Check: ShouldDownloadTranslationLayer
Filename: "{app}\EasyDroid.exe"; Description: "Launch EasyDroid"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
Type: filesandordirs; Name: "{app}\translation"
Type: filesandordirs; Name: "{app}\installer"

[Code]
var
  SkipTranslationDownload: Boolean;

function IsWin10OrNewer(): Boolean;
begin
  Result := GetWindowsVersion >= $0A000000;
end;

function WhpxLibraryPresent(): Boolean;
begin
  Result := FileExists(ExpandConstant('{sys}\WinHvPlatform.dll'));
end;

function WebView2Present(): Boolean;
var
  Version: String;
begin
  Result :=
    RegQueryStringValue(HKLM64,
      'SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}',
      'pv', Version) or
    RegQueryStringValue(HKCU,
      'SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}',
      'pv', Version);
end;

function InitializeSetup(): Boolean;
begin
  Result := True;

  if not IsWin10OrNewer() then
  begin
    MsgBox('EasyDroid requires 64-bit Windows 10 or newer.', mbError, MB_OK);
    Result := False;
    Exit;
  end;

  if not IsWin64 then
  begin
    MsgBox('EasyDroid requires a 64-bit version of Windows.', mbError, MB_OK);
    Result := False;
    Exit;
  end;

  if not WhpxLibraryPresent() then
    MsgBox('Windows Hypervisor Platform was not detected.' + #13#10#13#10 +
      'Enable the Windows feature "Windows Hypervisor Platform" and turn on ' +
      'virtualization in your firmware before starting the emulator. ' +
      'Setup can continue, but the emulator will not launch without WHPX.',
      mbInformation, MB_OK);

  if not WebView2Present() then
    MsgBox('Microsoft Edge WebView2 Runtime was not detected.' + #13#10#13#10 +
      'EasyDroid needs it for its interface. Install the Evergreen Runtime from ' +
      'https://developer.microsoft.com/microsoft-edge/webview2/ and run Setup again.',
      mbInformation, MB_OK);
end;

function ShouldDownloadTranslationLayer(): Boolean;
begin
  Result :=
    (not SkipTranslationDownload) and
    (not IsSilent) and
    WizardIsComponentSelected('translation') and
    FileExists(ExpandConstant('{app}\installer\translation-sources.json'));
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Response: Integer;
  SourcesPath: String;
begin
  if (CurStep = ssPostInstall) and WizardIsComponentSelected('translation') then
  begin
    SourcesPath := ExpandConstant('{app}\installer\translation-sources.json');

    if not FileExists(SourcesPath) then
    begin
      MsgBox('No verified translation-layer source file was bundled with this build.' + #13#10#13#10 +
        'EasyDroid will not download proprietary binaries without a pinned source and SHA-256. ' +
        'Install the translation layer later with download-translation-layer.ps1 and a verified ' +
        'translation-sources.json, or use a release that includes one.',
        mbInformation, MB_OK);
      SkipTranslationDownload := True;
      Exit;
    end;

    Response := MsgBox(
      'ARM application support (libhoudini or libndk) is optional and proprietary.' + #13#10#13#10 +
      'It is NOT part of EasyDroid. Setup will download it from official sources and verify a ' +
      'pinned SHA-256. You must comply with the provider license. Continue?',
      mbConfirmation, MB_YESNO);
    if Response <> IDYES then
      SkipTranslationDownload := True;
  end;
end;