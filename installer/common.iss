[Setup]
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
UsePreviousAppDir=no
UsePreviousPrivileges=no
UsePreviousTasks=no
DisableProgramGroupPage=yes
WizardStyle=modern dynamic
SetupIconFile=..\assets\logo.ico
OutputDir=..\target\installer
Compression=lzma2
SolidCompression=yes
CloseApplications=no
RestartApplications=no

[Code]
function AbsoluteDir(Value: String): String;
begin
  Result := RemoveBackslashUnlessRoot(Trim(Value));
  if (Pos('"', Result) <> 0) or (ExtractFileDrive(Result) = '') or
     (Copy(Result, Length(ExtractFileDrive(Result)) + 1, 1) <> '\') then
    Result := ''
  else
    Result := RemoveBackslashUnlessRoot(ExpandFileName(Result));
end;

function GetTempFileNameW(Dir, Prefix: String; Unique: Cardinal; Buffer: String): Cardinal;
  external 'GetTempFileNameW@kernel32.dll stdcall';

{ Probe with the account that will install this component. Avoid leaving
  empty directories behind if the user cancels or changes the destination. }
function CanWriteDestination(Dir: String): Boolean;
var
  Parent, Probe: String;
begin
  Result := False;
  while not DirExists(Dir) do begin
    if FileExists(Dir) then Exit;
    Parent := ExtractFileDir(Dir);
    if (Parent = '') or (Parent = Dir) then Exit;
    Dir := Parent;
  end;
  Probe := StringOfChar(#0, 260);
  if GetTempFileNameW(Dir, 'stt', 0, Probe) = 0 then Exit;
  SetLength(Probe, Pos(#0, Probe) - 1);
  Result := DeleteFile(Probe);
end;

#ifdef SyncthingId
function RegisteredDir(Root: Integer; Id, Exe: String): String;
var
  Dir: String;
begin
  Result := '';
  if RegQueryStringValue(Root,
     'Software\Microsoft\Windows\CurrentVersion\Uninstall\' + Id + '_is1',
     'InstallLocation', Dir) then begin
    Dir := AbsoluteDir(Dir);
    if (Dir <> '') and FileExists(AddBackslash(Dir) + Exe) then Result := Dir;
  end;
end;

{ Always called by the non-elevated wizard, including after the tray install. }
function FindSyncthing: String;
var
  Dir, Paths: String;
begin
  Dir := RegisteredDir(HKCU, '{#SyncthingId}', 'syncthing.exe');
  if Dir <> '' then begin
    Result := AddBackslash(Dir) + 'syncthing.exe';
    Exit;
  end;
  Result := ExpandConstant('{commonpf64}\Syncthing\syncthing.exe');
  if FileExists(Result) then Exit;
  Result := ExpandConstant('{localappdata}\Programs\Syncthing\syncthing.exe');
  if FileExists(Result) then Exit;
  Paths := GetEnv('PATH');
  StringChangeEx(Paths, '"', '', True);
  Result := FileSearch('syncthing.exe', Paths);
end;
#endif
