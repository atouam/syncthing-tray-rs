; The visible wizard owns only the per-user Syncthing installation.
#define SyncthingId "syncthing-tray.syncthing"
#include "common.iss"

[Setup]
AppId={#SyncthingId}
AppName=syncthing-tray
AppVerName=syncthing-tray {#TrayVersion}
AppVersion={#EngineVersion}
VersionInfoVersion={#TrayVersion}
UninstallDisplayName=Syncthing {#EngineVersion}
UninstallDisplayIcon={app}\syncthing.exe
AppPublisher=Syncthing Community
AppPublisherURL=https://syncthing.net/
AppSupportURL=https://docs.syncthing.net/
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\Syncthing
DisableDirPage=yes
Uninstallable=InstallEngine
CreateUninstallRegKey=InstallEngine
OutputBaseFilename=syncthing-tray-setup
AppMutex=Local\syncthing-tray

; Setup is named syncthing-tray, but this uninstaller removes only Syncthing.
#define EngineMessage(str Key) StringChange(ReadIni(AddBackslash(CompilerPath) + "Default.isl", "Messages", Key), "%1", "Syncthing")
[Messages]
UninstallAppFullTitle={#EngineMessage("UninstallAppFullTitle")}
ConfirmUninstall=Remove Syncthing? Your configuration, synced folders and syncthing-tray will be kept.
UninstallStatusLabel={#EngineMessage("UninstallStatusLabel")}
UninstalledAll={#EngineMessage("UninstalledAll")}
UninstalledMost={#EngineMessage("UninstalledMost")}

[Tasks]
Name: "engine"; Description: "Install Syncthing {#EngineVersion} for my account only"; Check: EngineMissing
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked

[Files]
Source: "..\target\installer\tray-package.exe"; Flags: dontcopy nocompression
Source: "{#EngineDir}\syncthing.exe"; DestDir: "{app}"; Flags: onlyifdoesntexist; Check: InstallEngine
Source: "{#EngineDir}\LICENSE.txt"; DestDir: "{app}"; Flags: onlyifdoesntexist; Check: InstallEngine
Source: "{#EngineDir}\AUTHORS.txt"; DestDir: "{app}"; Flags: onlyifdoesntexist; Check: InstallEngine
Source: "{#EngineDir}\README.txt"; DestDir: "{app}"; Flags: onlyifdoesntexist; Check: InstallEngine
Source: "..\target\installer\SOURCE.txt"; DestDir: "{app}"; Flags: onlyifdoesntexist; Check: InstallEngine

[Icons]
Name: "{userprograms}\Syncthing"; Filename: "{app}\syncthing.exe"; Parameters: "serve --no-console"; WorkingDir: "{app}"; Check: InstallEngine

[Run]
Filename: "{code:TrayFolder}\syncthing-tray.exe"; Description: "Launch syncthing-tray"; Flags: nowait postinstall skipifsilent

[Code]
var
  ScopePage: TInputOptionWizardPage;
  TrayPage, EnginePage: TInputDirWizardPage;
  ExistingEngine, UserTray, SharedTray: String;
  FixedScope, SharedScope, IncludeEngine, PartialInstall: Boolean;

function InitializeSetup: Boolean;
var
  I: Integer;
  Personal: Boolean;
begin
  Personal := False;
  SharedScope := False;
  for I := 1 to ParamCount do begin
    if CompareText(ParamStr(I), '/CURRENTUSER') = 0 then Personal := True;
    if CompareText(ParamStr(I), '/ALLUSERS') = 0 then SharedScope := True;
  end;
  Result := not (Personal and SharedScope);
  if not Result then
    SuppressibleMsgBox('Choose either /CURRENTUSER or /ALLUSERS.', mbError, MB_OK, IDOK);
  FixedScope := Personal or SharedScope;
end;

function ExistingTray: String;
begin
  if SharedScope then Result := SharedTray else Result := UserTray;
end;

procedure SetTrayDestination;
begin
  TrayPage.Values[0] := ExpandConstant('{param:DIR|}');
  if TrayPage.Values[0] <> '' then Exit;
  if ExistingTray <> '' then TrayPage.Values[0] := ExistingTray
  else if SharedScope then TrayPage.Values[0] := ExpandConstant('{commonpf64}\syncthing-tray')
  else TrayPage.Values[0] := ExpandConstant('{userpf}\syncthing-tray');
end;

function TrayFolder(Param: String): String;
begin
  Result := AbsoluteDir(TrayPage.Values[0]);
end;

function EngineMissing: Boolean;
begin
  Result := ExistingEngine = '';
end;

function InstallEngine: Boolean;
begin
  Result := IncludeEngine;
end;

procedure InitializeWizard;
begin
  ExistingEngine := FindSyncthing;
  UserTray := RegisteredDir(HKCU, 'syncthing-tray', 'syncthing-tray.exe');
  SharedTray := RegisteredDir(HKLM, 'syncthing-tray', 'syncthing-tray.exe');
  ScopePage := CreateInputOptionPage(wpWelcome, 'Install syncthing-tray',
    'Who should be able to use the tray?', '',
    True, False);
  if UserTray <> '' then ScopePage.Add('Update for me only')
  else ScopePage.Add('Install for me only');
  if SharedTray <> '' then ScopePage.Add('Update for all users (requires admin approval)')
  else ScopePage.Add('Install for all users (requires admin approval)');
  if not FixedScope then SharedScope := (UserTray = '') and (SharedTray <> '');
  ScopePage.SelectedValueIndex := Ord(SharedScope);

  TrayPage := CreateInputDirPage(ScopePage.ID, 'Tray installation folder',
    'Where should syncthing-tray be installed?', '', False, '');
  TrayPage.Add('Tray folder:');
  SetTrayDestination;

  EnginePage := CreateInputDirPage(wpSelectTasks, 'Syncthing installation folder',
    'Where should Syncthing be installed?', 'Choose a writable folder for automatic updates.', False, '');
  EnginePage.Add('Syncthing folder:');
  EnginePage.Values[0] := ExpandConstant('{param:ENGINEDIR|{localappdata}\Programs\Syncthing}');
  { /DIR belongs to the tray. Assign the actual per-user destination only at install time. }
  WizardForm.DirEdit.Text := ExpandConstant('{tmp}');
  if EngineMissing then
    WizardForm.SelectTasksLabel.Caption := 'Syncthing installs for your account only, even when the tray is shared.'
  else
    WizardForm.SelectTasksLabel.Caption := 'Using existing Syncthing at ' + ExistingEngine;
end;

function ShouldSkipPage(PageID: Integer): Boolean;
begin
  Result := ((PageID = ScopePage.ID) and FixedScope) or
    ((PageID = TrayPage.ID) and (ExistingTray <> '')) or
    ((PageID = EnginePage.ID) and (not EngineMissing or not WizardIsTaskSelected('engine')));
end;

function NextButtonClick(PageID: Integer): Boolean;
begin
  if (PageID = ScopePage.ID) and (ScopePage.SelectedValueIndex <> Ord(SharedScope)) then begin
    SharedScope := ScopePage.SelectedValueIndex = 1;
    SetTrayDestination;
  end;
  Result := True;
end;

function UpdateReadyMemo(Space, NewLine, MemoUserInfoInfo, MemoDirInfo, MemoTypeInfo,
  MemoComponentsInfo, MemoGroupInfo, MemoTasksInfo: String): String;
begin
  if ExistingTray <> '' then Result := 'Update syncthing-tray'
  else Result := 'Install syncthing-tray';
  if SharedScope then Result := Result + ' for all users'
  else Result := Result + ' for my account';
  Result := Result + NewLine + Space + TrayPage.Values[0];
  if EngineMissing and WizardIsTaskSelected('engine') then
    Result := Result + NewLine + 'Syncthing folder:' + NewLine + Space + EnginePage.Values[0]
  else if not EngineMissing then
    Result := Result + NewLine + 'Using existing Syncthing:' + NewLine + Space + ExistingEngine
  else Result := Result + NewLine + 'Tray only. Syncthing will not be installed.';
  Result := Result + NewLine + MemoTasksInfo;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  TrayDir, EngineDir, Params, Package: String;
  Code: Integer;
begin
  Result := '';
  TrayDir := TrayFolder('');
  EngineDir := AbsoluteDir(EnginePage.Values[0]);
  IncludeEngine := EngineMissing and WizardIsTaskSelected('engine') and (FindSyncthing = '');
  if (TrayDir = '') or FileExists(TrayDir) then
    Result := 'Choose an absolute installation folder for the tray.'
  else if (ExistingTray <> '') and (CompareText(TrayDir, ExistingTray) <> 0) then
    Result := 'Update the tray in its existing folder or uninstall it before moving it.'
  else if (SharedScope and (CompareText(TrayDir, UserTray) = 0)) or
          (not SharedScope and (CompareText(TrayDir, SharedTray) = 0)) then
    Result := 'The other installation scope already uses this folder. Choose a separate folder.'
  else if not SharedScope and not CanWriteDestination(TrayDir) then
    Result := 'Cannot write to the tray folder. Choose a folder your account can modify.'
  else if IncludeEngine then begin
    if (EngineDir = '') or FileExists(EngineDir) or (CompareText(EngineDir, TrayDir) = 0) then
      Result := 'Choose a separate, absolute installation folder for Syncthing.'
    else if FileExists(AddBackslash(EngineDir) + 'syncthing.exe') then
      Result := 'This folder already contains Syncthing. Add it to PATH and restart setup or choose a different folder.'
    else if not CanWriteDestination(EngineDir) then
      Result := 'Cannot write to the Syncthing folder. Choose a folder your account can modify.';
  end;
  if Result <> '' then Exit;

  Package := ExpandConstant('{tmp}\tray-package.exe');
  if not FileExists(Package) then ExtractTemporaryFile('tray-package.exe');
  if SharedScope then Params := '/ALLUSERS'
  else Params := '/CURRENTUSER';
  Params := Params + ' /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP- /DIR="' + TrayDir + '"';
  if WizardIsTaskSelected('desktopicon') then Params := Params + ' /TASKS=desktopicon';
  if not Exec(Package, Params, ExpandConstant('{tmp}'), SW_HIDE, ewWaitUntilTerminated, Code) then
    Result := 'Could not start tray setup. ' + SysErrorMessage(Code)
  else if (Code = 2) or (Code = 5) or (Code = 1223) then
    Result := 'Tray installation was cancelled. Retry to continue or cancel setup.'
  else if Code = 7 then
    Result := 'Tray setup could not prepare the destination. Check folder permissions and try again.'
  else if Code <> 0 then
    Result := Format('Tray installation failed (code %d). Check the destination and close any running tray.', [Code]);
  if Result <> '' then Exit;
  PartialInstall := True;

  { A copy may have appeared while Windows asked for approval. Never claim it. }
  IncludeEngine := IncludeEngine and (FindSyncthing = '') and
    not FileExists(AddBackslash(EngineDir) + 'syncthing.exe');
  if IncludeEngine then WizardForm.DirEdit.Text := EngineDir
  else WizardForm.DirEdit.Text := ExpandConstant('{tmp}');
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then PartialInstall := False;
end;

const
  Partial = 'The tray was installed, but setup did not finish. Run setup again to complete the installation.';

procedure DeinitializeSetup;
begin
  if PartialInstall then begin
    Log(Partial);
    SuppressibleMsgBox(Partial, mbInformation, MB_OK, IDOK);
  end;
end;
