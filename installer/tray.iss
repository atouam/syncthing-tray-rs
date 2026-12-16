; Silent tray package. Only this process requests elevation for /ALLUSERS.
#include "common.iss"

[Setup]
AppId=syncthing-tray
AppName=syncthing-tray
AppVersion={#TrayVersion}
VersionInfoVersion={#TrayVersion}
DefaultDirName={autopf}\syncthing-tray
PrivilegesRequired=admin
PrivilegesRequiredOverridesAllowed=commandline
OutputBaseFilename=tray-package
UninstallDisplayIcon={app}\syncthing-tray.exe
AppMutex=Local\syncthing-tray

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked

[Files]
Source: "{#TrayExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\syncthing-tray"; Filename: "{app}\syncthing-tray.exe"
Name: "{autodesktop}\syncthing-tray"; Filename: "{app}\syncthing-tray.exe"; Tasks: desktopicon

[Code]
const
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';
  OptionsKey = 'Software\syncthing-tray';

procedure CurStepChanged(Step: TSetupStep);
var
  Shell, Shortcut: Variant;
  Filename, Target: String;
begin
  if Step <> ssPostInstall then Exit;
  if WizardIsTaskSelected('desktopicon') then Exit;
  Filename := ExpandConstant('{autodesktop}\syncthing-tray.lnk');
  if not FileExists(Filename) then Exit;
  try
    Shell := CreateOleObject('WScript.Shell');
    Shortcut := Shell.CreateShortcut(Filename);
    Target := Shortcut.TargetPath;
    if CompareText(Target, ExpandConstant('{app}\syncthing-tray.exe')) = 0 then
      if not DeleteFile(Filename) then Log('Could not remove shortcut: ' + Filename);
  except
    Log('Leaving unverified shortcut in place: ' + Filename + ' ' + GetExceptionMessage);
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if not CanWriteDestination(ExpandConstant('{app}')) then
    Result := 'Cannot write to the tray installation folder.';
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
var
  Command, TrayExe: String;
begin
  if Step <> usPostUninstall then Exit;
  TrayExe := ExpandConstant('{app}\syncthing-tray.exe');
  if RegQueryStringValue(HKCU, RunKey, 'syncthing-tray', Command) then begin
    if (CompareText(Command, '"' + TrayExe + '"') <> 0) and
       (CompareText(Command, TrayExe) <> 0) then Exit;
    RegDeleteValue(HKCU, RunKey, 'syncthing-tray');
  end;
  RegDeleteValue(HKCU, OptionsKey, 'StartSyncthing');
  RegDeleteKeyIfEmpty(HKCU, OptionsKey);
end;
