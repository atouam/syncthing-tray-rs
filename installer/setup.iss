; Installs syncthing-tray for the current user. Syncthing is downloaded from
; GitHub into the tray folder if it is not on this computer. The tray finds
; Syncthing by itself and manages its own settings.
#define RunKey "Software\Microsoft\Windows\CurrentVersion\Run"

[Setup]
AppId=syncthing-tray
AppName=syncthing-tray
AppVersion={#TrayVersion}
AppPublisher=atouam
AppPublisherURL=https://github.com/atouam/syncthing-tray-rs
VersionInfoVersion={#TrayVersion}
DefaultDirName={localappdata}\Programs\syncthing-tray
DisableDirPage=no
DirExistsWarning=no
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
ArchiveExtraction=full
AppMutex=Local\syncthing-tray
CloseApplications=no
WizardStyle=modern dynamic
SetupIconFile=..\assets\logo.ico
UninstallDisplayIcon={app}\syncthing-tray.exe
OutputDir=..\target\installer
OutputBaseFilename=syncthing-tray-setup
Compression=lzma2
SolidCompression=yes

[Tasks]
; Offered only on a first install, so an update keeps the choice made in Settings.
Name: "startup"; Description: "Start automatically when I sign in"; Check: FirstInstall
Name: "syncthing"; Description: "Download and install Syncthing (not found on this computer)"; Check: SyncthingMissing

[Files]
Source: "{#TrayExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
; The uninstaller asks before removing these.
Source: "{tmp}\syncthing\syncthing.exe"; DestDir: "{app}\syncthing"; Flags: external onlyifdoesntexist uninsneveruninstall; Tasks: syncthing
Source: "{tmp}\syncthing\LICENSE.txt"; DestDir: "{app}\syncthing"; Flags: external onlyifdoesntexist uninsneveruninstall; Tasks: syncthing

[Icons]
Name: "{autoprograms}\syncthing-tray"; Filename: "{app}\syncthing-tray.exe"

[Registry]
Root: HKCU; Subkey: "{#RunKey}"; ValueType: string; ValueName: "syncthing-tray"; ValueData: """{app}\syncthing-tray.exe"""; Tasks: startup

[UninstallDelete]
Type: files; Name: "{userappdata}\syncthing-tray\settings.json"
Type: dirifempty; Name: "{userappdata}\syncthing-tray"

[Run]
Filename: "{app}\syncthing-tray.exe"; Description: "Open syncthing-tray now"; Flags: nowait postinstall skipifsilent

[Code]
const
  LatestRelease = 'https://api.github.com/repos/syncthing/syncthing/releases/latest';

var
  DownloadPage: TDownloadWizardPage;

function FirstInstall: Boolean;
begin
  Result := WizardForm.PrevAppDir = '';
end;

{ Looks in the same places as the tray. }
function FindSyncthing: String;
var
  Paths: String;
begin
  Paths := GetEnv('PATH');
  StringChangeEx(Paths, '"', '', True);
  Result := FileSearch('syncthing.exe', AddBackslash(WizardDirValue) + 'syncthing;' +
    ExpandConstant('{commonpf64}\Syncthing;{localappdata}\Programs\Syncthing;') + Paths);
end;

function SyncthingMissing: Boolean;
begin
  Result := FindSyncthing = '';
end;

procedure InitializeWizard;
var
  Status: TNewStaticText;
begin
  Status := TNewStaticText.Create(WizardForm);
  Status.Parent := WizardForm.SelectDirPage;
  Status.SetBounds(WizardForm.DirEdit.Left, WizardForm.DirEdit.Top + WizardForm.DirEdit.Height + ScaleY(24),
    WizardForm.SelectDirPage.Width - WizardForm.DirEdit.Left, ScaleY(60));
  Status.AutoSize := False;
  Status.WordWrap := True;
  if SyncthingMissing then
    Status.Caption := 'Syncthing was not found on this computer.' + #13#10 +
      'Setup can download it for you in the next step.'
  else
    Status.Caption := 'Syncthing found. It will be used and not changed:' + #13#10 + FindSyncthing;

  { An installed tray is updated in place. }
  WizardForm.DirEdit.Enabled := FirstInstall;
  WizardForm.DirBrowseButton.Enabled := FirstInstall;
  DownloadPage := CreateDownloadPage('Downloading Syncthing',
    'Please wait while Setup downloads the latest version from GitHub.', nil);
  DownloadPage.ShowBaseNameInsteadOfUrl := True;
end;

function GetTempFileNameW(Dir, Prefix: String; Unique: Cardinal; Buffer: String): Cardinal;
  external 'GetTempFileNameW@kernel32.dll stdcall';

{ Tests the closest existing folder, so cancelling leaves no empty folders behind. }
function CanWrite(Dir: String): Boolean;
var
  Parent, Probe: String;
begin
  Result := False;
  while not DirExists(Dir) do begin
    Parent := ExtractFileDir(Dir);
    if FileExists(Dir) or (Parent = '') or (Parent = Dir) then Exit;
    Dir := Parent;
  end;
  Probe := StringOfChar(#0, 260);
  if GetTempFileNameW(Dir, 'stt', 0, Probe) = 0 then Exit;
  SetLength(Probe, Pos(#0, Probe) - 1);
  Result := DeleteFile(Probe);
end;

{ Returns an empty string when the folder can be used. }
function FolderProblem: String;
begin
  Result := '';
  if not CanWrite(WizardDirValue) then
    Result := 'You do not have permission to install in this folder:' + #13#10#13#10 +
      WizardDirValue + #13#10#13#10 + 'Choose a folder in your user account.';
end;

function NextButtonClick(PageID: Integer): Boolean;
var
  Problem: String;
begin
  Result := True;
  { Silent installs report the same problem from PrepareToInstall. }
  if (PageID <> wpSelectDir) or WizardSilent then Exit;
  Problem := FolderProblem;
  if Problem = '' then Exit;
  MsgBox(Problem, mbError, MB_OK);
  Result := False;
end;

{ Downloads the latest release and checks it against the SHA-256 published by GitHub. }
procedure DownloadSyncthing;
var
  Json: AnsiString;
  Info, Url, Hash: String;
  Start, Next: Integer;
begin
  DownloadPage.Clear;
  DownloadPage.Add(LatestRelease, 'release.json', '');
  DownloadPage.Download;
  if not LoadStringFromFile(ExpandConstant('{tmp}\release.json'), Json) then Json := '';
  Info := String(Json);
  Start := Pos('/syncthing-windows-amd64-v', Info);
  if Start = 0 then RaiseException('No Syncthing download found.');
  while Info[Start - 1] <> '"' do Start := Start - 1;
  Url := Copy(Info, Start, Length(Info));
  Url := Copy(Url, 1, Pos('"', Url) - 1);
  { The digest is listed before the address of the same file. }
  Info := Copy(Info, 1, Start);
  Next := Pos('"sha256:', Info);
  while Next > 0 do begin
    Info := Copy(Info, Next + 8, Length(Info));
    Hash := Copy(Info, 1, 64);
    Next := Pos('"sha256:', Info);
  end;
  if (Pos('https://github.com/syncthing/syncthing/releases/download/', Url) <> 1) or
     (Length(Hash) <> 64) then
    RaiseException('Unexpected Syncthing release information.');

  DownloadPage.Clear;
  DownloadPage.Add(Url, 'syncthing.zip', Hash);
  DownloadPage.Download;
  ExtractArchive(ExpandConstant('{tmp}\syncthing.zip'), ExpandConstant('{tmp}\syncthing'), '', False, nil);
  if not FileExists(ExpandConstant('{tmp}\syncthing\syncthing.exe')) then
    RaiseException('The download does not contain syncthing.exe.');
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := FolderProblem;
  if (Result <> '') or not WizardIsTaskSelected('syncthing') then Exit;
  DownloadPage.Show;
  try
    try
      DownloadSyncthing;
    except
      Result := 'Could not download Syncthing. ' + AddPeriod(GetExceptionMessage) + #13#10#13#10 +
        'Check your internet connection, then click Back to try again or to install without Syncthing.';
    end;
  finally
    DownloadPage.Hide;
  end;
end;

procedure RemoveSyncthing(Exe: String);
var
  Dir: String;
  Tries, Code: Integer;
begin
  Dir := ExtractFileDir(Exe);
  { Windows does not delete a program while it runs. }
  if not DeleteFile(Exe) then begin
    Exec(Exe, 'cli operations shutdown', Dir, SW_HIDE, ewWaitUntilTerminated, Code);
    for Tries := 1 to 30 do begin
      if DeleteFile(Exe) then Break;
      Sleep(500);
    end;
  end;
  if FileExists(Exe) then begin
    SuppressibleMsgBox('Syncthing could not be removed. Stop it, then delete this folder:' + #13#10#13#10 +
      Dir, mbError, MB_OK, IDOK);
    Exit;
  end;
  DeleteFile(Exe + '.old');
  DeleteFile(AddBackslash(Dir) + 'LICENSE.txt');
  RemoveDir(Dir);
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
var
  Exe: String;
begin
  if Step <> usUninstall then Exit;
  RegDeleteValue(HKCU, '{#RunKey}', 'syncthing-tray');
  Exe := ExpandConstant('{app}\syncthing\syncthing.exe');
  if not FileExists(Exe) then Exit;
  if SuppressibleMsgBox('Also remove Syncthing?' + #13#10#13#10 +
     'It was installed with syncthing-tray. Your synced files and settings will be kept either way.',
     mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES then
    RemoveSyncthing(Exe);
end;
