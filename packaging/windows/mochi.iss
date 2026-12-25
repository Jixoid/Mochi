; SPDX-License-Identifier: MPL-2.0
;
; This Source Code Form is subject to the terms of the Mozilla Public
; License, v. 2.0. If a copy of the MPL was not distributed with this
; file, You can obtain one at https://mozilla.org/MPL/2.0/.
;
; Copyright Kadir Aydın

#ifndef MyAppVersion
  #define MyAppVersion "0.8.0"
#endif

#ifndef SourceDir
  #define SourceDir "..\..\target\release"
#endif

#ifndef RepoRoot
  #define RepoRoot "..\.."
#endif

#ifndef OutputDir
  #define OutputDir "..\..\dist"
#endif

#ifndef OutputBaseFilename
  #define OutputBaseFilename "mochi-" + MyAppVersion + "-x86_64-pc-windows-msvc-setup"
#endif

[Setup]
AppId={{8F3B6E2A-4D9C-4E7A-9B1F-6C2A8E4D5F10}
AppName=Mochi
AppVersion={#MyAppVersion}
AppVerName=Mochi {#MyAppVersion}
AppPublisher=Kadir Aydın
AppPublisherURL=https://github.com/Jixoid/Mochi
AppSupportURL=https://github.com/Jixoid/Mochi/issues
AppUpdatesURL=https://github.com/Jixoid/Mochi/releases
DefaultDirName={autopf}\Mochi
DefaultGroupName=Mochi
AllowNoIcons=yes
LicenseFile={#RepoRoot}\LICENSE
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
SetupIconFile=mochi.ico
UninstallDisplayIcon={app}\mochi.ico
UninstallDisplayName=Mochi
ChangesEnvironment=yes
OutputDir={#OutputDir}
OutputBaseFilename={#OutputBaseFilename}

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "turkish"; MessagesFile: "compiler:Languages\Turkish.isl"

[CustomMessages]
english.AddToPath=Add Mochi CLI to PATH
english.AdditionalTasks=Additional tasks:
turkish.AddToPath=Mochi CLI'yi PATH ortam değişkenine ekle
turkish.AdditionalTasks=Ek görevler:

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "addtopath"; Description: "{cm:AddToPath}"; GroupDescription: "{cm:AdditionalTasks}"

[Files]
Source: "{#SourceDir}\mochi-studio.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\mochi-hub.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\mochi.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\mochi-server.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\mochi-game.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RepoRoot}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RepoRoot}\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RepoRoot}\README.tr.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "mochi.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\Mochi Hub"; Filename: "{app}\mochi-hub.exe"; IconFilename: "{app}\mochi.ico"
Name: "{group}\{cm:UninstallProgram,Mochi}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\Mochi Hub"; Filename: "{app}\mochi-hub.exe"; IconFilename: "{app}\mochi.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\mochi-hub.exe"; Description: "{cm:LaunchProgram,Mochi Hub}"; Flags: nowait postinstall skipifsilent

[Code]
function GetEnvRootKey: Integer;
begin
  if IsAdminInstallMode then
    Result := HKEY_LOCAL_MACHINE
  else
    Result := HKEY_CURRENT_USER;
end;

function GetEnvSubKey: string;
begin
  if IsAdminInstallMode then
    Result := 'SYSTEM\CurrentControlSet\Control\Session Manager\Environment'
  else
    Result := 'Environment';
end;

function NormalizeDir(const Dir: string): string;
begin
  Result := Trim(Dir);
  while (Length(Result) > 1) and (Result[Length(Result)] = '\') do
    Delete(Result, Length(Result), 1);
end;

procedure EnvAddPath(Path: string);
var
  RootKey: Integer;
  SubKey: string;
  Paths: string;
  Remaining: string;
  Entry: string;
  NormTarget: string;
  SemiPos: Integer;
begin
  RootKey := GetEnvRootKey;
  SubKey := GetEnvSubKey;
  NormTarget := NormalizeDir(Path);
  if NormTarget = '' then
    Exit;

  if not RegQueryStringValue(RootKey, SubKey, 'Path', Paths) then
    Paths := '';

  Remaining := Paths;
  while Remaining <> '' do
  begin
    SemiPos := Pos(';', Remaining);
    if SemiPos > 0 then
    begin
      Entry := Copy(Remaining, 1, SemiPos - 1);
      Delete(Remaining, 1, SemiPos);
    end
    else
    begin
      Entry := Remaining;
      Remaining := '';
    end;

    if CompareText(NormalizeDir(Entry), NormTarget) = 0 then
      Exit;
  end;

  if (Paths <> '') and (Paths[Length(Paths)] <> ';') then
    Paths := Paths + ';';
  Paths := Paths + NormTarget;

  if not RegWriteExpandStringValue(RootKey, SubKey, 'Path', Paths) then
    Log(Format('Failed to update PATH with [%s]', [NormTarget]));
end;

procedure EnvRemovePath(Path: string);
var
  RootKey: Integer;
  SubKey: string;
  Paths: string;
  Remaining: string;
  NewPaths: string;
  Entry: string;
  NormTarget: string;
  SemiPos: Integer;
  Removed: Boolean;
begin
  RootKey := GetEnvRootKey;
  SubKey := GetEnvSubKey;
  NormTarget := NormalizeDir(Path);
  if NormTarget = '' then
    Exit;

  if not RegQueryStringValue(RootKey, SubKey, 'Path', Paths) then
    Exit;

  Remaining := Paths;
  NewPaths := '';
  Removed := False;

  while Remaining <> '' do
  begin
    SemiPos := Pos(';', Remaining);
    if SemiPos > 0 then
    begin
      Entry := Copy(Remaining, 1, SemiPos - 1);
      Delete(Remaining, 1, SemiPos);
    end
    else
    begin
      Entry := Remaining;
      Remaining := '';
    end;

    if CompareText(NormalizeDir(Entry), NormTarget) = 0 then
    begin
      Removed := True;
    end
    else if Trim(Entry) <> '' then
    begin
      if NewPaths <> '' then
        NewPaths := NewPaths + ';';
      NewPaths := NewPaths + Entry;
    end;
  end;

  if Removed then
  begin
    if not RegWriteExpandStringValue(RootKey, SubKey, 'Path', NewPaths) then
      Log(Format('Failed to remove [%s] from PATH', [NormTarget]));
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and WizardIsTaskSelected('addtopath') then
    EnvAddPath(ExpandConstant('{app}'));
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    EnvRemovePath(ExpandConstant('{app}'));
end;
