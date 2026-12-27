#define Shell "gpui"
#define ShellMarker "ArdiaApp.dll"
#define LoginItemName "Ardia"
#define RetiredLoginItemName "Ardia WebUI"
#ifndef CompressionLevel
#define CompressionLevel "lzma2/max"
#endif
#define Staging "Ardia.update"
#ifndef SolidCompressionMode
#define SolidCompressionMode "yes"
#endif

[Setup]
AppId={{47A92F18-32B0-4548-A1EF-72C217FE1836}
AppName=Ardia
AppVersion={#Version}
AppVerName=Ardia {#Version}
AppPublisher=Ardia
AppPublisherURL=https://ardia.dev
AppSupportURL=https://github.com/ardia-browser/ardia/issues
DefaultDirName={localappdata}\Programs\Ardia
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
PrivilegesRequired=lowest
OutputDir={#Out}
OutputBaseFilename=Ardia-Setup-{#Cpu}
Compression={#CompressionLevel}
#ifndef NoLzmaThreads
LZMANumBlockThreads=8
LZMAUseSeparateProcess=yes
#endif
SolidCompression={#SolidCompressionMode}
ArchitecturesAllowed={#Allowed}
ArchitecturesInstallIn64BitMode={#Allowed}
SetupIconFile={#Icon}
UninstallDisplayIcon={app}\Ardia.ico
UninstallDisplayName=Ardia
WizardStyle=modern
CloseApplications=yes
RestartApplications=no
ChangesAssociations=yes
ChangesEnvironment=yes
#ifdef InstalledBytes
UninstallDisplaySize={#InstalledBytes}
#endif

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked

[Files]
#ifdef RetiredList
Source: "{#RetiredList}"; DestName: "retired-shell.txt"; Flags: dontcopy
#endif
#ifdef KeptList
Source: "{#KeptList}"; DestName: "kept-files.txt"; Flags: dontcopy
#endif
Source: "{#Source}\*"; DestDir: "{tmp}\ready"; Flags: dontcopy recursesubdirs ignoreversion
#ifdef ShellManifest
Source: "{#ShellManifest}"; DestDir: "{tmp}\ready"; DestName: "ardia-{#Shell}-files.txt"; Flags: dontcopy
#endif
Source: "{#Icon}"; DestDir: "{tmp}\ready"; DestName: "Ardia.ico"; Flags: dontcopy solidbreak
Source: "{#Source}\*"; DestDir: "{code:NewFilesFolder}"; Flags: recursesubdirs createallsubdirs ignoreversion; Check: not UsesReadyFiles
#ifdef ShellManifest
Source: "{#ShellManifest}"; DestDir: "{code:NewFilesFolder}"; DestName: "ardia-{#Shell}-files.txt"; Flags: ignoreversion; Check: not UsesReadyFiles
#endif
Source: "{#Icon}"; DestDir: "{code:NewFilesFolder}"; DestName: "Ardia.ico"; Flags: ignoreversion; AfterInstall: PutNewFilesInPlace
Source: "{code:NoFileUnlessRefused}"; DestDir: "{app}"; Flags: external skipifsourcedoesntexist ignoreversion

[UninstallDelete]
Type: filesandordirs; Name: "{app}\{#Staging}"
#ifdef UninstallList
#include UninstallList
#endif
Type: files; Name: "{app}\debug.log"
Type: dirifempty; Name: "{app}"

[Registry]
Root: HKCU; Subkey: "Software\Classes\ArdiaHTM"; ValueType: string; ValueName: ""; ValueData: "Ardia HTML Document"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\ArdiaHTM"; ValueType: string; ValueName: "AppUserModelId"; ValueData: "Ardia.Browser"
Root: HKCU; Subkey: "Software\Classes\ArdiaHTM\Application"; ValueType: string; ValueName: "ApplicationName"; ValueData: "Ardia"
Root: HKCU; Subkey: "Software\Classes\ArdiaHTM\Application"; ValueType: string; ValueName: "ApplicationIcon"; ValueData: "{app}\Ardia.exe,0"
Root: HKCU; Subkey: "Software\Classes\ArdiaHTM\Application"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Browse the web"
Root: HKCU; Subkey: "Software\Classes\ArdiaHTM\Application"; ValueType: string; ValueName: "ApplicationCompany"; ValueData: "Ardia"
Root: HKCU; Subkey: "Software\Classes\ArdiaHTM\Application"; ValueType: string; ValueName: "AppUserModelId"; ValueData: "Ardia.Browser"
Root: HKCU; Subkey: "Software\Classes\ArdiaHTM\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\Ardia.exe,0"
Root: HKCU; Subkey: "Software\Classes\ArdiaHTM\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\Ardia.exe"" --single-argument %1"
Root: HKCU; Subkey: "Software\Classes\ArdiaPDF"; ValueType: string; ValueName: ""; ValueData: "Ardia PDF Document"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\ArdiaPDF"; ValueType: string; ValueName: "AppUserModelId"; ValueData: "Ardia.Browser"
Root: HKCU; Subkey: "Software\Classes\ArdiaPDF\Application"; ValueType: string; ValueName: "ApplicationName"; ValueData: "Ardia"
Root: HKCU; Subkey: "Software\Classes\ArdiaPDF\Application"; ValueType: string; ValueName: "ApplicationIcon"; ValueData: "{app}\Ardia.exe,0"
Root: HKCU; Subkey: "Software\Classes\ArdiaPDF\Application"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Browse the web"
Root: HKCU; Subkey: "Software\Classes\ArdiaPDF\Application"; ValueType: string; ValueName: "ApplicationCompany"; ValueData: "Ardia"
Root: HKCU; Subkey: "Software\Classes\ArdiaPDF\Application"; ValueType: string; ValueName: "AppUserModelId"; ValueData: "Ardia.Browser"
Root: HKCU; Subkey: "Software\Classes\ArdiaPDF\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\Ardia.exe,0"
Root: HKCU; Subkey: "Software\Classes\ArdiaPDF\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\Ardia.exe"" --single-argument %1"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Ardia"; ValueType: string; ValueName: ""; ValueData: "Ardia"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Ardia\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "Ardia"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Ardia\Capabilities"; ValueType: string; ValueName: "ApplicationIcon"; ValueData: "{app}\Ardia.exe,0"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Ardia\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Browse the web"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Ardia\Capabilities\FileAssociations"; ValueType: string; ValueName: ".htm"; ValueData: "ArdiaHTM"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Ardia\Capabilities\FileAssociations"; ValueType: string; ValueName: ".html"; ValueData: "ArdiaHTM"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Ardia\Capabilities\FileAssociations"; ValueType: string; ValueName: ".pdf"; ValueData: "ArdiaPDF"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Ardia\Capabilities\FileAssociations"; ValueType: string; ValueName: ".shtml"; ValueData: "ArdiaHTM"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Ardia\Capabilities\FileAssociations"; ValueType: string; ValueName: ".svg"; ValueData: "ArdiaHTM"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Ardia\Capabilities\FileAssociations"; ValueType: string; ValueName: ".webp"; ValueData: "ArdiaHTM"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Ardia\Capabilities\FileAssociations"; ValueType: string; ValueName: ".xht"; ValueData: "ArdiaHTM"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Ardia\Capabilities\FileAssociations"; ValueType: string; ValueName: ".xhtml"; ValueData: "ArdiaHTM"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Ardia\Capabilities\StartMenu"; ValueType: string; ValueName: "StartMenuInternet"; ValueData: "Ardia"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Ardia\Capabilities\URLAssociations"; ValueType: string; ValueName: "http"; ValueData: "ArdiaHTM"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Ardia\Capabilities\URLAssociations"; ValueType: string; ValueName: "https"; ValueData: "ArdiaHTM"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Ardia\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\Ardia.exe,0"
Root: HKCU; Subkey: "Software\Clients\StartMenuInternet\Ardia\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\Ardia.exe"""
Root: HKCU; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "Ardia"; ValueData: "Software\Clients\StartMenuInternet\Ardia\Capabilities"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.htm\OpenWithProgids"; ValueType: string; ValueName: "ArdiaHTM"; ValueData: ""; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.html\OpenWithProgids"; ValueType: string; ValueName: "ArdiaHTM"; ValueData: ""; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.pdf\OpenWithProgids"; ValueType: string; ValueName: "ArdiaPDF"; ValueData: ""; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.shtml\OpenWithProgids"; ValueType: string; ValueName: "ArdiaHTM"; ValueData: ""; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.svg\OpenWithProgids"; ValueType: string; ValueName: "ArdiaHTM"; ValueData: ""; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.webp\OpenWithProgids"; ValueType: string; ValueName: "ArdiaHTM"; ValueData: ""; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.xht\OpenWithProgids"; ValueType: string; ValueName: "ArdiaHTM"; ValueData: ""; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.xhtml\OpenWithProgids"; ValueType: string; ValueName: "ArdiaHTM"; ValueData: ""; Flags: uninsdeletevalue

[Icons]
Name: "{autoprograms}\Ardia"; Filename: "{app}\Ardia.exe"; IconFilename: "{app}\Ardia.ico"; AppUserModelID: "Ardia.Browser"
Name: "{autodesktop}\Ardia"; Filename: "{app}\Ardia.exe"; IconFilename: "{app}\Ardia.ico"; AppUserModelID: "Ardia.Browser"; Tasks: desktopicon

[Run]
Filename: "{app}\Ardia.exe"; Description: "Open Ardia"; Flags: nowait postinstall skipifsilent
Filename: "{app}\Ardia.exe"; Flags: nowait skipifnotsilent; Check: OpensAfterwards

[Code]
type
  TDigest = array[0..31] of Byte;

function BCryptHash(Algorithm, Secret, SecretSize, Data, DataSize: Cardinal; var Digest: TDigest; DigestSize: Cardinal): Cardinal;
  external 'BCryptHash@bcrypt.dll stdcall delayload';
function CreateFile(Name: String; Access, Share, Security, Disposition, Flags, Template: Cardinal): Cardinal;
  external 'CreateFileW@kernel32.dll stdcall';
function CreateFileMapping(Handle, Security, Protect, SizeHigh, SizeLow, Name: Cardinal): Cardinal;
  external 'CreateFileMappingW@kernel32.dll stdcall';
function CloseHandle(Handle: Cardinal): Boolean;
  external 'CloseHandle@kernel32.dll stdcall';
function SetFileInformationByHandle(Handle: Cardinal; InformationClass: Integer; var DeleteOnClose: Byte; Size: Cardinal): Boolean;
  external 'SetFileInformationByHandle@kernel32.dll stdcall';
function CreateHardLink(NewName, ExistingName: String; Security: Cardinal): Boolean;
  external 'CreateHardLinkW@kernel32.dll stdcall';
function MapViewOfFile(Mapping, Access, OffsetHigh, OffsetLow, Size: Cardinal): Cardinal;
  external 'MapViewOfFile@kernel32.dll stdcall';
function UnmapViewOfFile(Address: Cardinal): Boolean;
  external 'UnmapViewOfFile@kernel32.dll stdcall';
function CompareMemory(First, Second, Size: Cardinal): Cardinal;
  external 'RtlCompareMemory@ntdll.dll stdcall';
function MoveFileEx(ExistingName, NewName: String; Flags: Cardinal): Boolean;
  external 'MoveFileExW@kernel32.dll stdcall';
function FlushFileBuffers(Handle: Cardinal): Boolean;
  external 'FlushFileBuffers@kernel32.dll stdcall';
function GetFileAttributes(Name: String): Cardinal;
  external 'GetFileAttributesW@kernel32.dll stdcall';
function GetTickCount64: Int64;
  external 'GetTickCount64@kernel32.dll stdcall';
function GetSystemMetrics(Index: Integer): Integer;
  external 'GetSystemMetrics@user32.dll stdcall';

function RelaunchAsked: Boolean;
begin
  Result := ExpandConstant('{param:relaunch|0}') = '1';
end;

function PrepareAsked: Boolean;
begin
  Result := ExpandConstant('{param:prepare|0}') = '1';
end;

function OpenedByNobody(Path: String): Boolean;
var
  Handle: Cardinal;
begin
  Handle := CreateFile(Path, $40000000, 0, 0, 3, $80, 0);
  Result := Handle <> $FFFFFFFF;
  if Result then CloseHandle(Handle);
end;

function ReplaceableWhileOpen(Path: String): Boolean;
var
  Handle: Cardinal;
  SecondName: String;
  Mark: Byte;
begin
  Result := False;
  Handle := CreateFile(Path, $00010000, 7, 0, 3, $80, 0);
  if Handle = $FFFFFFFF then Exit;
  CloseHandle(Handle);
  SecondName := ExpandConstant('{tmp}\update-check-') + ExtractFileName(Path);
  if not FileExists(SecondName) and not CreateHardLink(SecondName, Path, 0) then Exit;
  Handle := CreateFile(SecondName, $00010000, 7, 0, 3, $80, 0);
  if Handle = $FFFFFFFF then Exit;
  Mark := 1;
  Result := SetFileInformationByHandle(Handle, 4, Mark, 1);
  CloseHandle(Handle);
end;

function BlocksUpdate(Path: String): Boolean;
begin
  Result := FileExists(Path) and not OpenedByNobody(Path) and not ReplaceableWhileOpen(Path);
end;

function AppBlocksUpdate: Boolean;
begin
  Result := BlocksUpdate(ExpandConstant('{app}\Ardia.exe')) or BlocksUpdate(ExpandConstant('{app}\chrome.dll')) or BlocksUpdate(ExpandConstant('{app}\ArdiaApp.dll'));
end;

function FolderBlocksUpdate(Folder: String): Boolean;
var
  Found: TFindRec;
  Extension: String;
begin
  Result := False;
  if not FindFirst(Folder + '\*', Found) then Exit;
  try
    repeat
      Extension := Lowercase(ExtractFileExt(Found.Name));
      if (Found.Attributes and $400) <> 0 then
        Continue
      else if (Found.Attributes and $10) <> 0 then
        Result := (Found.Name <> '.') and (Found.Name <> '..') and FolderBlocksUpdate(Folder + '\' + Found.Name)
      else if (Extension = '.exe') or (Extension = '.dll') or (Extension = '.chm') then
        Result := BlocksUpdate(Folder + '\' + Found.Name);
    until Result or not FindNext(Found);
  finally
    FindClose(Found);
  end;
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if (CurPageID <> wpPreparing) or not RelaunchAsked or PrepareAsked then Exit;
  if FolderBlocksUpdate(ExpandConstant('{app}')) then
  begin
    WizardForm.PreparingYesRadio.Checked := True;
    Exit;
  end;
  Log('The programs using Ardia''s files allow replacing them, so none of them is closed');
  WizardForm.PreparingNoRadio.Checked := True;
end;

function IsAppControlBlock(Code: Integer): Boolean;
begin
  case Code of
    786, 1260, 4551, 4556, 4557, 4558, 4559, 4580, 4581, 4582: Result := True;
  else
    Result := False;
  end;
end;

function ImageBlock(Path: String): Integer;
var
  Handle, Section: Cardinal;
begin
  Result := 0;
  Handle := CreateFile(Path, $A0000000, 1, 0, 3, $80, 0);
  if Handle = $FFFFFFFF then
    Result := DLLGetLastError
  else
  begin
    Section := CreateFileMapping(Handle, 0, $1000020, 0, 0, 0);
    if Section = 0 then
      Result := DLLGetLastError
    else
      CloseHandle(Section);
    CloseHandle(Handle);
  end;
  if not IsAppControlBlock(Result) then Result := 0;
end;

function NewFilesBlock(Folder: String): Integer;
var
  Names: TArrayOfString;
  I: Integer;
begin
  Result := 0;
  Names := ['Ardia.exe', 'ArdiaApp.dll', 'chrome_elf.dll', 'chrome.dll'];
  for I := 0 to GetArrayLength(Names) - 1 do
  begin
    if not FileExists(Folder + '\' + Names[I]) then
    begin
      Log('The new ' + Names[I] + ' was not unpacked, so nothing is installed');
      Result := -1;
      Exit;
    end;
    Result := ImageBlock(Folder + '\' + Names[I]);
    if Result <> 0 then
    begin
      Log('Windows blocks ' + Names[I] + ' (error ' + IntToStr(Result) + '), so nothing is installed');
      Exit;
    end;
  end;
  Log('No app-control block was found for the new files');
end;

function ArdiaRuns(Launcher: String; IfUnknown: Boolean): Boolean;
var
  Locator, Service, Found: Variant;
begin
  Result := IfUnknown;
  try
    StringChangeEx(Launcher, '\', '\\', True);
    StringChangeEx(Launcher, '''', '\''', True);
    Locator := CreateOleObject('WbemScripting.SWbemLocator');
    Service := Locator.ConnectServer('.', 'root\CIMV2');
    Found := Service.ExecQuery('SELECT ProcessId FROM Win32_Process WHERE ExecutablePath = ''' + Launcher + ''' AND NOT CommandLine LIKE ''%Ardia.exe" --type=[a-z]%'' AND NOT CommandLine LIKE ''%Ardia.exe --type=[a-z]%''');
    Result := Found.Count > 0;
  except
    Log('Whether Ardia still runs could not be checked: ' + GetExceptionMessage);
  end;
end;

function ArdiaLeftOpen: Boolean;
var
  Launcher: String;
  Waited: Integer;
begin
  Result := False;
  if RelaunchAsked or WizardSilent then Exit;
  Launcher := ExpandConstant('{app}\Ardia.exe');
  while AppBlocksUpdate and ArdiaRuns(Launcher, False) do
  begin
    if MsgBox('Ardia is open, so setup can''t install this version yet.' + #13#10#13#10 + 'Choose Quit Ardia in Ardia''s menu, then click Retry. Or click Cancel to install nothing.', mbInformation, MB_RETRYCANCEL) <> IDRETRY then
    begin
      Log('Ardia stays open, so nothing is installed');
      Result := True;
      Exit;
    end;
    Waited := 0;
    while AppBlocksUpdate and (Waited < 10000) do
    begin
      Sleep(250);
      Waited := Waited + 250;
    end;
  end;
end;

procedure ReopenArdia;
var
  Launcher: String;
  Code: Integer;
begin
  Launcher := ExpandConstant('{app}\Ardia.exe');
  if GetSystemMetrics($2000) <> 0 then
    Log('Windows is shutting down, so Ardia stays closed')
  else if ArdiaRuns(Launcher, True) then
    Log('Ardia still runs, so it is not opened again')
  else if Exec(Launcher, '', '', SW_SHOWNORMAL, ewNoWait, Code) then
    Log('Ardia opens again on the version it had')
  else
    Log('The installed Ardia did not reopen: ' + SysErrorMessage(Code));
end;

procedure ReopenAfterBlock(Block: Integer);
begin
  if not SaveStringToFile(ExpandConstant('{srcexe}') + '.blocked', IntToStr(Block), False) then
    Log('The reason for the block could not be noted for Ardia');
  ReopenArdia;
end;

const
  Replace = $1;
  ReplaceAndWait = $1 or $8;
  InUseText = 'Ardia is still running, or another program is using its files, so this update was not installed. Quit Ardia and update again.';
  ReadyList = 'ardia-ready-files.txt';
  DiskText = 'Setup could not check the new files, so nothing was installed or changed. Make sure this PC has free disk space, then run this installer again.';

var
  UpdateKnown, IsUpdate, SwapRefused, Installing, ReadyFilesUsed: Boolean;
  RefusedText: String;

function StagingFolder: String;
begin
  Result := ExpandConstant('{app}\{#Staging}');
end;

function UpdatesAnInstall: Boolean;
begin
  if not UpdateKnown then
  begin
    IsUpdate := FileExists(ExpandConstant('{app}\{#ShellMarker}'));
    UpdateKnown := True;
  end;
  Result := IsUpdate;
end;

function NewFilesFolder(Param: String): String;
begin
  if UpdatesAnInstall then
    Result := StagingFolder + '\new'
  else
    Result := ExpandConstant('{app}');
end;

function UsesReadyFiles: Boolean;
begin
  Result := ReadyFilesUsed;
end;

procedure RegisterExtraCloseApplicationsResources;
var
  Found: TFindRec;
  Folder, Extension: String;
begin
  if not UpdatesAnInstall then Exit;
  Folder := ExpandConstant('{app}');
  if not FindFirst(Folder + '\*', Found) then Exit;
  try
    repeat
      Extension := Lowercase(ExtractFileExt(Found.Name));
      if ((Found.Attributes and $10) = 0) and ((Extension = '.exe') or (Extension = '.dll')) then
        RegisterExtraCloseApplicationsResource(False, Folder + '\' + Found.Name);
    until not FindNext(Found);
  finally
    FindClose(Found);
  end;
end;

procedure ListFiles(Folder, Below: String; Names: TStringList);
var
  Found: TFindRec;
begin
  if not FindFirst(Folder + '\' + Below + '*', Found) then Exit;
  try
    repeat
      if (Found.Attributes and $410) <> $10 then
        Names.Add(Below + Found.Name)
      else if (Found.Name <> '.') and (Found.Name <> '..') then
        ListFiles(Folder, Below + Found.Name + '\', Names);
    until not FindNext(Found);
  finally
    FindClose(Found);
  end;
end;

procedure MoveToPosition(Names: TStringList; Name: String; Position: Integer);
var
  I: Integer;
begin
  I := Names.IndexOf(Name);
  if I < 0 then Exit;
  Names.Delete(I);
  if Position > Names.Count then Position := Names.Count;
  Names.Insert(Position, Name);
end;

function WrittenToDisk(Path: String): Boolean;
var
  Handle: Cardinal;
begin
  Handle := CreateFile(Path, $40000000, 1, 0, 3, $80, 0);
  Result := Handle <> $FFFFFFFF;
  if not Result then Exit;
  Result := FlushFileBuffers(Handle);
  CloseHandle(Handle);
end;

function MovedAsideAndReplaced(Source, Target, Busy: String): Boolean;
begin
  Result := MoveFileEx(Target, Busy, Replace);
  if not Result then Exit;
  Result := MoveFileEx(Source, Target, Replace);
  if not Result then MoveFileEx(Busy, Target, Replace);
end;

function ReplacedBefore(Source, Target, Busy: String; Deadline: Int64): Boolean;
var
  Waited: Boolean;
begin
  Waited := False;
  repeat
    if Waited then Sleep(250);
    Result := MoveFileEx(Source, Target, Replace);
    if not Result and (Busy <> '') then Result := MovedAsideAndReplaced(Source, Target, Busy);
    if Result and Waited then Log('Update: ' + Target + ' was in use for a moment');
    Waited := True;
  until Result or (GetTickCount64 >= Deadline);
end;

function RemovedBefore(Path, Busy: String; Deadline: Int64): Boolean;
begin
  Result := not FileExists(Path) or DeleteFile(Path) or MoveFileEx(Path, Busy, Replace);
  while not Result and (GetTickCount64 < Deadline) do
  begin
    Sleep(250);
    Result := DeleteFile(Path) or MoveFileEx(Path, Busy, Replace);
  end;
end;

function MappedFile(Path: String): Cardinal;
var
  Handle, Section: Cardinal;
begin
  Result := 0;
  Handle := CreateFile(Path, $80000000, 7, 0, 3, $80, 0);
  if Handle = $FFFFFFFF then Exit;
  Section := CreateFileMapping(Handle, 0, 2, 0, 0, 0);
  if Section <> 0 then
  begin
    Result := MapViewOfFile(Section, 4, 0, 0, 0);
    CloseHandle(Section);
  end;
  CloseHandle(Handle);
end;

function SameFile(First, Second: String): Boolean;
var
  FirstSize, SecondSize: Int64;
  FirstView, SecondView: Cardinal;
begin
  Result := False;
  if not FileSize64(First, FirstSize) or not FileSize64(Second, SecondSize) or (FirstSize <> SecondSize) then Exit;
  Result := FirstSize = 0;
  if Result then Exit;
  FirstView := MappedFile(First);
  if FirstView = 0 then Exit;
  SecondView := MappedFile(Second);
  if SecondView <> 0 then
  begin
    Result := CompareMemory(FirstView, SecondView, FirstSize) = FirstSize;
    UnmapViewOfFile(SecondView);
  end;
  UnmapViewOfFile(FirstView);
end;

procedure LeaveOutUnchanged(Names: TStringList);
var
  I: Integer;
begin
  for I := Names.Count - 1 downto 0 do
    if SameFile(StagingFolder + '\new\' + Names[I], ExpandConstant('{app}\') + Names[I]) then
      Names.Delete(I);
end;

function NewFileInPlace(Name: String; Index: Integer): Boolean;
var
  Busy: String;
begin
  if (Name <> '{#ShellMarker}') and (Name <> 'chrome.dll') then Busy := StagingFolder + '\busy-' + IntToStr(Index);
  Result := ReplacedBefore(StagingFolder + '\new\' + Name, ExpandConstant('{app}\') + Name, Busy, GetTickCount64 + 5000);
end;

function OldFilesBack(Names: TStringList; Count: Integer): Boolean;
var
  I: Integer;
  Target, Kept: String;
  Deadline: Int64;
begin
  Result := True;
  Deadline := GetTickCount64 + 60000;
  for I := Count - 1 downto 0 do
  begin
    Target := ExpandConstant('{app}\') + Names[I];
    Kept := StagingFolder + '\old\' + Names[I];
    if FileExists(Kept) then
    begin
      if SameFile(Kept, Target) then Continue;
      if ReplacedBefore(Kept, Target, StagingFolder + '\back-' + IntToStr(I), Deadline) then Continue;
      Log('Update: could not put the old ' + Names[I] + ' back: ' + SysErrorMessage(DLLGetLastError));
      Result := False;
    end
    else if FileExists(StagingFolder + '\added\' + Names[I]) and not RemovedBefore(Target, StagingFolder + '\back-' + IntToStr(I), Deadline) then
    begin
      Log('Update: could not remove the new ' + Names[I] + ': ' + SysErrorMessage(DLLGetLastError));
      Result := False;
    end;
  end;
end;

function KeepOldFiles(Names: TStringList): Boolean;
var
  I: Integer;
  Target, Kept, Added: String;
begin
  Result := False;
  for I := 0 to Names.Count - 1 do
  begin
    Target := ExpandConstant('{app}\') + Names[I];
    Kept := StagingFolder + '\old\' + Names[I];
    Added := StagingFolder + '\added\' + Names[I];
    if DirExists(Target) then
    begin
      Log('Update: a folder is in the place of the new ' + Names[I]);
      Exit;
    end;
    if FileExists(Target) then
    begin
      if not ForceDirectories(ExtractFileDir(Kept)) or not (CreateHardLink(Kept, Target, 0) or FileCopy(Target, Kept, True)) then
      begin
        Log('Update: could not keep the old ' + Names[I] + ': ' + SysErrorMessage(DLLGetLastError));
        Exit;
      end;
    end
    else if not ForceDirectories(ExtractFileDir(Added)) or not ForceDirectories(ExtractFileDir(Target)) or not SaveStringToFile(Added, '', False) then
      Exit;
    if not WrittenToDisk(StagingFolder + '\new\' + Names[I]) then
    begin
      Log('Update: the new ' + Names[I] + ' could not be written to the disk');
      Exit;
    end;
  end;
  try
    Names.SaveToFile(StagingFolder + '\swap.partial');
  except
    Log('Update: the list of files could not be written: ' + GetExceptionMessage);
    Exit;
  end;
  Result := WrittenToDisk(StagingFolder + '\swap.partial') and MoveFileEx(StagingFolder + '\swap.partial', StagingFolder + '\swap.txt', ReplaceAndWait);
end;

function StagingCleared(KeepsReady: Boolean): Boolean;
begin
  Result := RemovedBefore(StagingFolder + '\swap.txt', StagingFolder + '\swap.done', GetTickCount64 + 5000);
  if not Result then
  begin
    Log('Update: the list of files is in use, so the next setup clears the rest');
    Exit;
  end;
  DelTree(StagingFolder + '\*', False, True, False);
  DelTree(StagingFolder + '\new', True, True, True);
  DelTree(StagingFolder + '\old', True, True, True);
  DelTree(StagingFolder + '\added', True, True, True);
  if not KeepsReady then DelTree(StagingFolder + '\ready', True, True, True);
  RemoveDir(StagingFolder);
  Result := not DirExists(StagingFolder + '\new') and not DirExists(StagingFolder + '\old') and not DirExists(StagingFolder + '\added') and not FileExists(StagingFolder + '\done.txt');
  if not Result then Log('Update: ' + StagingFolder + ' could not be cleared');
end;

function InterruptedSwapUndone: Boolean;
var
  Names: TStringList;
begin
  Result := True;
  if not DirExists(StagingFolder) then Exit;
  if FileExists(StagingFolder + '\swap.txt') and not FileExists(StagingFolder + '\done.txt') then
  begin
    Log('Update: an earlier update stopped halfway, so the old files go back first');
    Names := TStringList.Create;
    try
      ListFiles(StagingFolder + '\old', '', Names);
      ListFiles(StagingFolder + '\added', '', Names);
      Result := OldFilesBack(Names, Names.Count);
    finally
      Names.Free;
    end;
  end;
  Result := Result and StagingCleared(True);
end;

function LibrariesFree(Folder: String): Boolean;
var
  Deadline: Int64;
begin
  Deadline := GetTickCount64 + 5000;
  Result := not BlocksUpdate(Folder + '\{#ShellMarker}') and not BlocksUpdate(Folder + '\chrome.dll');
  while not Result and (GetTickCount64 < Deadline) do
  begin
    Sleep(250);
    Result := not BlocksUpdate(Folder + '\{#ShellMarker}') and not BlocksUpdate(Folder + '\chrome.dll');
  end;
  if not Result then Log('Update: a program still uses the libraries in ' + Folder);
end;

function ExistingFolder(Folder: String): String;
begin
  Result := Folder;
  while not DirExists(Result) and (ExtractFileDir(Result) <> Result) do
    Result := ExtractFileDir(Result);
end;

procedure RefuseInstall(Why: String);
begin
  SwapRefused := True;
  RefusedText := Why;
  SuppressibleMsgBox(Why, mbError, MB_OK, IDOK);
  WizardForm.Close;
end;

function BlockText(Block: Integer): String;
begin
  if Block < 0 then
    Result := DiskText
  else
    Result := 'Windows would block this version of Ardia (Windows error ' + IntToStr(Block) + '), so nothing was installed or changed. Running this installer again will not help while the block is on. See ardia.dev/docs/windows-blocked';
end;

procedure PutNewFilesInPlace;
var
  Names: TStringList;
  Replaced, Block: Integer;
  Done, OldKept, OldComplete: Boolean;
begin
  Installing := False;
  Block := NewFilesBlock(NewFilesFolder(''));
  if Block <> 0 then
  begin
    if UpdatesAnInstall then StagingCleared(False);
    if RelaunchAsked then ReopenAfterBlock(Block);
    RefuseInstall(BlockText(Block));
    Exit;
  end;
  if not UpdatesAnInstall then Exit;
  Names := TStringList.Create;
  try
    ListFiles(StagingFolder + '\new', '', Names);
    LeaveOutUnchanged(Names);
    MoveToPosition(Names, 'chrome.dll', 0);
    MoveToPosition(Names, '{#ShellMarker}', 0);
    MoveToPosition(Names, 'Ardia.build.json', Names.Count);
    Replaced := 0;
    OldKept := KeepOldFiles(Names);
    Done := OldKept and LibrariesFree(ExpandConstant('{app}'));
    if Done then Log('Update: the swap of ' + IntToStr(Names.Count) + ' files begins');
    while Done and (Replaced < Names.Count) do
    begin
      Done := NewFileInPlace(Names[Replaced], Replaced);
      if Done then
      begin
        Replaced := Replaced + 1;
        if Names[Replaced - 1] = 'chrome.dll' then Done := LibrariesFree(StagingFolder + '\old');
      end
      else
        Log('Update: ' + Names[Replaced] + ' is in use, so the old version stays: ' + SysErrorMessage(DLLGetLastError));
    end;
    if Done then
    begin
      Log('Update: all ' + IntToStr(Replaced) + ' new files are in place');
      if Replaced > 0 then WrittenToDisk(ExpandConstant('{app}\') + Names[Replaced - 1]);
      SaveStringToFile(StagingFolder + '\done.txt', '', False);
      StagingCleared(False);
      Exit;
    end;
    if (Replaced < Names.Count) and OldKept and not FileExists(ExpandConstant('{app}\') + Names[Replaced]) then Replaced := Replaced + 1;
    OldComplete := OldFilesBack(Names, Replaced);
    if OldComplete then
    begin
      Log('Update: the old version is complete again');
      StagingCleared(False);
    end;
  finally
    Names.Free;
  end;
  if not OldComplete then
    Log('Update: the old version is not complete yet, so Ardia stays closed and the next setup finishes the way back')
  else if RelaunchAsked and OldKept then
    ReopenArdia
  else if RelaunchAsked then
    ReopenAfterBlock(-1);
  if OldKept then
    RefuseInstall(InUseText)
  else
    RefuseInstall(DiskText);
end;

function NoFileUnlessRefused(Param: String): String;
begin
  if SwapRefused and WizardSilent then RaiseException(RefusedText);
  Result := ExpandConstant('{tmp}\no-such-file');
end;

procedure CancelButtonClick(CurPageID: Integer; var Cancel, Confirm: Boolean);
begin
  if SwapRefused then Confirm := False;
end;

function GetCustomSetupExitCode: Integer;
begin
  Result := 0;
  if SwapRefused then Result := 5;
end;

function OpensAfterwards: Boolean;
begin
  Result := RelaunchAsked and not SwapRefused;
end;

function VersionComplete: Boolean;
begin
  Result := not FileExists(StagingFolder + '\swap.txt') or FileExists(StagingFolder + '\done.txt');
end;

function FilesWithSizes(Folder: String): String;
var
  Names: TStringList;
  I: Integer;
  Size: Int64;
begin
  Result := '{#Version} {#Cpu}' + #13#10;
  Names := TStringList.Create;
  try
    ListFiles(Folder, '', Names);
    Names.Sort;
    for I := 0 to Names.Count - 1 do
      if Names[I] <> ReadyList then
      begin
        if ((GetFileAttributes(Folder + '\' + Names[I]) and $400) <> 0) or not FileSize64(Folder + '\' + Names[I], Size) then Size := -1;
        Result := Result + IntToStr(Size) + '|' + Names[I] + #13#10;
      end;
  finally
    Names.Free;
  end;
end;

function CompleteIn(Folder: String): Boolean;
var
  Listed: AnsiString;
begin
  Result := ((GetFileAttributes(Folder) and $410) = $10) and LoadStringFromFile(Folder + '\' + ReadyList, Listed) and (String(Listed) = FilesWithSizes(Folder));
end;

function HasContent(Path, Expected: String): Boolean;
var
  Size: Int64;
  View: Cardinal;
  Digest: TDigest;
  Found: String;
  I: Integer;
begin
  View := MappedFile(Path);
  Result := (View <> 0) and FileSize64(Path, Size) and (BCryptHash($41, 0, 0, View, Size, Digest, 32) = 0);
  if View <> 0 then UnmapViewOfFile(View);
  for I := 0 to 31 do Found := Found + Format('%.2x', [Digest[I]]);
  Result := Result and (CompareText(Found, Expected) = 0);
end;

function ProgramsIntactIn(Folder: String): Boolean;
begin
  Log('Update: the content of the programs that were unpacked ahead is checked');
  Result := HasContent(Folder + '\Ardia.exe', '{#GetSHA256OfFile(Source + "\Ardia.exe")}') and HasContent(Folder + '\ArdiaApp.dll', '{#GetSHA256OfFile(Source + "\ArdiaApp.dll")}')
    and HasContent(Folder + '\chrome_elf.dll', '{#GetSHA256OfFile(Source + "\chrome_elf.dll")}') and HasContent(Folder + '\chrome.dll', '{#GetSHA256OfFile(Source + "\chrome.dll")}');
  if Result then
    Log('Update: their content is right')
  else
    Log('Update: their content is damaged');
end;

function FolderMoved(Source, Target: String): Boolean;
var
  Deadline: Int64;
begin
  Deadline := GetTickCount64 + 5000;
  Result := MoveFileEx(Source, Target, $8);
  while not Result and DirExists(Source) and not DirExists(Target) and (GetTickCount64 < Deadline) do
  begin
    Sleep(250);
    Result := MoveFileEx(Source, Target, $8);
  end;
end;

function ReadyFilesTakenOrGone: Boolean;
var
  Taken: String;
begin
  Result := True;
  ReadyFilesUsed := False;
  if not DirExists(StagingFolder + '\ready') then Exit;
  Taken := StagingFolder + '\new';
  ReadyFilesUsed := UpdatesAnInstall and FolderMoved(StagingFolder + '\ready', Taken) and CompleteIn(Taken) and ProgramsIntactIn(Taken) and DeleteFile(Taken + '\' + ReadyList);
  if ReadyFilesUsed then
    Log('Update: the files that were unpacked ahead are used')
  else
  begin
    Log('Update: the files that were unpacked ahead are damaged, not complete or not for this version, so everything is unpacked');
    Result := StagingCleared(False);
  end;
end;

function UnpackedAndScanned(Folder: String): Boolean;
var
  Names: TStringList;
  Extension: String;
  I: Integer;
begin
  Result := False;
  ExtractTemporaryFiles('{tmp}\ready\*');
  Names := TStringList.Create;
  try
    ListFiles(Folder, '', Names);
    for I := 0 to Names.Count - 1 do
    begin
      if not WrittenToDisk(Folder + '\' + Names[I]) then Exit;
      Extension := Lowercase(ExtractFileExt(Names[I]));
      if (Extension = '.exe') or (Extension = '.dll') then ImageBlock(Folder + '\' + Names[I]);
    end;
  finally
    Names.Free;
  end;
  Result := (NewFilesBlock(Folder) = 0) and SaveStringToFile(Folder + '\' + ReadyList, FilesWithSizes(Folder), False) and WrittenToDisk(Folder + '\' + ReadyList);
end;

procedure PrepareUpdate;
var
  Ready, Unpacked, Installed, Before: String;
#ifdef NeededMB
  FreeBytes, TotalBytes: Int64;
#endif
begin
  Ready := StagingFolder + '\ready';
  Unpacked := ExpandConstant('{tmp}\ready');
  Installed := ExpandConstant('{app}\Ardia.build.json');
  Before := ExpandConstant('{tmp}\installed.json');
  if not UpdatesAnInstall or FileExists(StagingFolder + '\swap.txt') or not CreateHardLink(Before, Installed, 0) then
  begin
    Log('Update: nothing is unpacked ahead, because no complete Ardia is installed on the disk of the temporary folder');
    Exit;
  end;
  if CompleteIn(Ready) then
  begin
    Log('Update: the files of this version are already unpacked');
    Exit;
  end;
  DelTree(Ready, True, True, True);
  RemoveDir(StagingFolder);
#ifdef NeededMB
  if GetSpaceOnDisk64(ExpandConstant('{app}'), FreeBytes, TotalBytes) and (FreeBytes div 1048576 < {#NeededMB}) then
  begin
    Log('Update: too little free disk space to unpack ahead');
    Exit;
  end;
#endif
  if UnpackedAndScanned(Unpacked) and (CreateDir(StagingFolder) or DirExists(StagingFolder)) and FolderMoved(Unpacked, Ready) then
    Log('Update: the files are unpacked and wait in ' + Ready)
  else
    Log('Update: the files could not be unpacked ahead');
  if SameFile(Ready + '\Ardia.build.json', Installed) or not SameFile(Before, Installed) then
  begin
    Log('Update: another setup installed Ardia meanwhile, so the unpacked files go');
    DelTree(Ready, True, True, True);
  end;
  RemoveDir(StagingFolder);
end;

function WaitLimit: Integer;
begin
  Result := StrToIntDef(ExpandConstant('{param:waitlimit|30000}'), 30000);
  if (Result < 0) or (Result > 30000) then Result := 30000;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Waited: Integer;
  Blocked: Boolean;
  FreeBytes, TotalBytes: Int64;
begin
  Result := '';
  if PrepareAsked then
  begin
    Result := 'This setup only unpacked the update ahead, so nothing was installed or changed.';
    try
      PrepareUpdate;
    except
      Log('Update: the files could not be unpacked ahead: ' + GetExceptionMessage);
    end;
    Exit;
  end;
  if ArdiaLeftOpen then
  begin
    Result := 'Ardia is still open, so nothing was installed or changed. Quit Ardia, then run this installer again.';
    Exit;
  end;
  Waited := 0;
  Blocked := RelaunchAsked and AppBlocksUpdate;
  while Blocked and (Waited < WaitLimit) do
  begin
    Sleep(250);
    Waited := Waited + 250;
    Blocked := AppBlocksUpdate;
  end;
  if Blocked then
  begin
    Log('Ardia was still running, or another program kept its files from being replaced, for ' + IntToStr(Waited) + ' ms, so the update stops without changing it');
    Result := InUseText;
    if VersionComplete then ReopenArdia;
    Exit;
  end;
  if not InterruptedSwapUndone or not ReadyFilesTakenOrGone then
  begin
    Result := InUseText;
    if RelaunchAsked and VersionComplete then ReopenArdia;
    Exit;
  end;
#ifdef NeededMB
  if not ReadyFilesUsed and GetSpaceOnDisk64(ExistingFolder(ExpandConstant('{app}')), FreeBytes, TotalBytes) and (FreeBytes div 1048576 < {#NeededMB}) then
  begin
    if UpdatesAnInstall then
      Result := 'Ardia needs {#NeededMB} MB of free disk space to update, but only ' + IntToStr(FreeBytes div 1048576) + ' MB is free. Your current version of Ardia is untouched and keeps working. Free some space, then update again.'
    else
      Result := 'Ardia needs {#NeededMB} MB of free disk space to install, but only ' + IntToStr(FreeBytes div 1048576) + ' MB is free. Free some space, then install again.';
    Log(Result);
    if RelaunchAsked then ReopenAfterBlock(-1);
    Exit;
  end;
#endif
end;

const
  LoginItemsKey = 'Software\Microsoft\Windows\CurrentVersion\Run';
  LoginApprovalsKey = 'Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run';
  PendingOwnParentKey = 'Software\Ardia';
  PendingOwnKey = 'Software\Ardia\PendingOwnFiles';

function PendingOwnValue: String;
begin
  Result := Lowercase(ExpandConstant('{app}'));
end;

function LaunchesThisArdia(Command: String): Boolean;
var
  Exe, Rest, Next: String;
begin
  Result := False;
  Exe := ExpandConstant('{app}\Ardia.exe');
  Command := Trim(Command);
  if CompareText(Copy(Command, 1, Length(Exe) + 2), '"' + Exe + '"') = 0 then
    Rest := Copy(Command, Length(Exe) + 3, Length(Command))
  else if CompareText(Copy(Command, 1, Length(Exe)), Exe) = 0 then
    Rest := Copy(Command, Length(Exe) + 1, Length(Command))
  else
    Exit;
  Next := Copy(Rest, 1, 1);
  if (Next <> '') and (Next <> ' ') and (Next <> #9) then Exit;
  Rest := Trim(Rest);
  Result := (Rest = '') or (CompareText(Rest, '--ardia-shell=webui') = 0) or (CompareText(Rest, '--ardia-shell=rnw') = 0);
end;

function LoginItemLaunchesThisArdia(Name: String): Boolean;
var
  Command: String;
begin
  Result := RegQueryStringValue(HKCU, LoginItemsKey, Name, Command) and LaunchesThisArdia(Command);
end;

function WriteLoginItem(Name: String): Boolean;
var
  Command, Wanted: String;
begin
  Wanted := '"' + ExpandConstant('{app}\Ardia.exe') + '"';
  Result := RegQueryStringValue(HKCU, LoginItemsKey, Name, Command) and (Command = Wanted);
  if Result then Exit;
  Result := RegWriteStringValue(HKCU, LoginItemsKey, Name, Wanted);
  if Result then
    Log('Login item ' + Name + ': now ' + Wanted)
  else
    Log('Login item ' + Name + ': could not be written');
end;

function CarryLoginItemApproval(DestExisted: Boolean): Boolean;
var
  Approval: AnsiString;
begin
  Result := True;
  if DestExisted then Exit;
  if RegValueExists(HKCU, LoginApprovalsKey, '{#RetiredLoginItemName}') then
  begin
    Result := RegQueryBinaryValue(HKCU, LoginApprovalsKey, '{#RetiredLoginItemName}', Approval);
    if Result then
      Result := RegWriteBinaryValue(HKCU, LoginApprovalsKey, '{#LoginItemName}', Approval);
  end
  else if RegValueExists(HKCU, LoginApprovalsKey, '{#LoginItemName}') then
    Result := RegDeleteValue(HKCU, LoginApprovalsKey, '{#LoginItemName}');
  if not Result then
    Log('Login item {#LoginItemName}: its approval could not be carried over, so {#RetiredLoginItemName} stays');
end;

procedure ForgetLoginItem(Name: String);
begin
  RegDeleteValue(HKCU, LoginItemsKey, Name);
  RegDeleteValue(HKCU, LoginApprovalsKey, Name);
end;

procedure MoveLoginItem(DestExisted: Boolean);
begin
  if not CarryLoginItemApproval(DestExisted) then
  begin
    WriteLoginItem('{#RetiredLoginItemName}');
    Exit;
  end;
  if not WriteLoginItem('{#LoginItemName}') then
  begin
    if not DestExisted then ForgetLoginItem('{#LoginItemName}');
    WriteLoginItem('{#RetiredLoginItemName}');
    Exit;
  end;
  if RegDeleteValue(HKCU, LoginItemsKey, '{#RetiredLoginItemName}') then
  begin
    RegDeleteValue(HKCU, LoginApprovalsKey, '{#RetiredLoginItemName}');
    Log('Login item {#RetiredLoginItemName}: moved to {#LoginItemName}');
  end
  else if not DestExisted then
  begin
    ForgetLoginItem('{#LoginItemName}');
    Log('Login item {#RetiredLoginItemName}: could not be removed, so {#LoginItemName} was taken back and {#RetiredLoginItemName} stays');
  end;
end;

procedure UpdateLoginItems;
var
  DestExisted: Boolean;
begin
  DestExisted := RegValueExists(HKCU, LoginItemsKey, '{#LoginItemName}');
  if LoginItemLaunchesThisArdia('{#RetiredLoginItemName}') then
  begin
    if DestExisted and not LoginItemLaunchesThisArdia('{#LoginItemName}') then
      WriteLoginItem('{#RetiredLoginItemName}')
    else
      MoveLoginItem(DestExisted);
  end
  else if LoginItemLaunchesThisArdia('{#LoginItemName}') then
    WriteLoginItem('{#LoginItemName}');
end;

#ifdef RetiredList
const
  InvalidFileAttributes = $FFFFFFFF;
  ReparsePointAttribute = $400;
  DirectoryAttribute = $10;

var
  PreviousOwnFound: Boolean;
  PreviousOwn: TArrayOfString;

function IsReparsePoint(Path: String): Boolean;
var
  Attributes: Cardinal;
begin
  Attributes := GetFileAttributes(Path);
  Result := (Attributes <> InvalidFileAttributes) and ((Attributes and ReparsePointAttribute) <> 0);
end;

function OwnedEntryValid(Entry: String): Boolean;
begin
  Result := (Entry <> '') and (Pos('..', Entry) = 0) and (Pos(':', Entry) = 0) and (Pos('/', Entry) = 0) and (Copy(Entry, 1, 1) <> '\') and (Copy(Entry, Length(Entry), 1) <> '\');
end;

function ExactEntryValid(Entry: String): Boolean;
begin
  Result := OwnedEntryValid(Entry) and (Pos('*', Entry) = 0) and (Pos('?', Entry) = 0);
end;

function PathWithoutLinks(Folder, Relative: String): Boolean;
var
  Rest, Path: String;
  Slash: Integer;
begin
  Result := False;
  if IsReparsePoint(Folder) then Exit;
  Path := Folder;
  Rest := Relative;
  Slash := Pos('\', Rest);
  while Slash > 0 do
  begin
    Path := Path + '\' + Copy(Rest, 1, Slash - 1);
    if IsReparsePoint(Path) then Exit;
    Rest := Copy(Rest, Slash + 1, Length(Rest) - Slash);
    Slash := Pos('\', Rest);
  end;
  Result := not IsReparsePoint(Path + '\' + Rest);
end;

function InList(List: TStringList; Entry: String): Boolean;
var
  I: Integer;
  Item: String;
begin
  Result := False;
  for I := 0 to List.Count - 1 do
  begin
    Item := List[I];
    if (Copy(Item, Length(Item), 1) = '\') and (CompareText(Copy(Entry, 1, Length(Item)), Item) = 0) then
    begin
      Result := True;
      Exit;
    end;
    if CompareText(Item, Entry) = 0 then
    begin
      Result := True;
      Exit;
    end;
  end;
end;

function ReadManifest(Folder, Name: String; var Entries: TArrayOfString): Boolean;
var
  Path: String;
begin
  Result := False;
  Path := Folder + '\' + Name;
  if not FileExists(Path) then Exit;
  if not PathWithoutLinks(Folder, Name) then Exit;
  Result := LoadStringsFromFile(Path, Entries);
end;

procedure RemoveOwnedFile(Folder, Relative: String; Removed, Failed: TStringList);
var
  Full: String;
begin
  Full := Folder + '\' + Relative;
  if not FileExists(Full) then Exit;
  if not PathWithoutLinks(Folder, Relative) then
  begin
    Log('Owned files: skipped ' + Relative + ' because a link sits in its path');
    Exit;
  end;
  if DeleteFile(Full) then
    Removed.Add(Relative)
  else
  begin
    Failed.Add(Relative);
    Log('Owned files: could not remove ' + Relative);
  end;
end;

procedure RemoveInEachFolder(Folder, FileName: String; Kept, Removed, Failed: TStringList);
var
  Found: TFindRec;
begin
  if not FindFirst(Folder + '\*', Found) then Exit;
  try
    repeat
      if ((Found.Attributes and DirectoryAttribute) <> 0) and (Found.Name <> '.') and (Found.Name <> '..') and ((Found.Attributes and ReparsePointAttribute) = 0) then
        if InList(Kept, Found.Name + '\' + FileName) then
          Log('Retired shell: ' + Found.Name + '\' + FileName + ' is kept, so it stays')
        else
          RemoveOwnedFile(Folder, Found.Name + '\' + FileName, Removed, Failed);
    until not FindNext(Found);
  finally
    FindClose(Found);
  end;
end;

procedure RemoveEmptyFolders(Folder: String; Removed: TStringList);
var
  I: Integer;
  Parent, Current: String;
begin
  for I := 0 to Removed.Count - 1 do
  begin
    Parent := ExtractFileDir(Removed[I]);
    while (Parent <> '') and (Parent <> '.') do
    begin
      Current := Folder + '\' + Parent;
      if not PathWithoutLinks(Folder, Parent) then Break;
      if not RemoveDir(Current) then Break;
      Parent := ExtractFileDir(Parent);
    end;
  end;
end;

function KeepOwnership(Path: String; Failed: TStringList): Boolean;
var
  I: Integer;
  Lines: TArrayOfString;
  Pending, Earlier: String;
begin
  Result := True;
  if Failed.Count = 0 then Exit;
  SetArrayLength(Lines, Failed.Count);
  for I := 0 to Failed.Count - 1 do
    Lines[I] := Failed[I];
  if SaveStringsToUTF8FileWithoutBOM(Path, Lines, True) then Exit;
  Result := False;
  Pending := Failed[0];
  for I := 1 to Failed.Count - 1 do
    Pending := Pending + #0 + Failed[I];
  if RegQueryMultiStringValue(HKCU, PendingOwnKey, PendingOwnValue, Earlier) and (Earlier <> '') then
    Pending := Earlier + #0 + Pending;
  Result := RegWriteMultiStringValue(HKCU, PendingOwnKey, PendingOwnValue, Pending);
  if Result then
    Log('Own files: ' + Path + ' could not record the files left behind, so the next install retries them from ' + PendingOwnKey)
  else
    Log('Own files: neither ' + Path + ' nor ' + PendingOwnKey + ' could record the files left behind');
end;

procedure AddPendingOwnFiles;
var
  Pending, Entry: String;
  Split, Count: Integer;
begin
  if not RegQueryMultiStringValue(HKCU, PendingOwnKey, PendingOwnValue, Pending) then Exit;
  Count := GetArrayLength(PreviousOwn);
  while Pending <> '' do
  begin
    Split := Pos(#0, Pending);
    if Split = 0 then
    begin
      Entry := Pending;
      Pending := '';
    end
    else
    begin
      Entry := Copy(Pending, 1, Split - 1);
      Pending := Copy(Pending, Split + 1, Length(Pending));
    end;
    if Trim(Entry) <> '' then
    begin
      SetArrayLength(PreviousOwn, Count + 1);
      PreviousOwn[Count] := Trim(Entry);
      Count := Count + 1;
      PreviousOwnFound := True;
    end;
  end;
end;

procedure ReadKeptFiles(Kept: TStringList);
var
  Entries: TArrayOfString;
  I: Integer;
begin
#ifdef KeptList
  if not FileExists(ExpandConstant('{tmp}\kept-files.txt')) then
    ExtractTemporaryFile('kept-files.txt');
  if not LoadStringsFromFile(ExpandConstant('{tmp}\kept-files.txt'), Entries) then
  begin
    Log('Retired shell: the list of kept files could not be read');
    Exit;
  end;
  for I := 0 to GetArrayLength(Entries) - 1 do
    if Trim(Entries[I]) <> '' then
      Kept.Add(Trim(Entries[I]));
#endif
end;

function RemoveRetiredShell(Folder: String; Failed: TStringList): Boolean;
var
  Entry: String;
  Entries, WebUiOwned: TArrayOfString;
  WebUiListed, WebUiUnread: Boolean;
  Removed, Kept: TStringList;
  I: Integer;
begin
  Result := False;
  WebUiListed := ReadManifest(Folder, 'ardia-webui-files.txt', WebUiOwned);
  WebUiUnread := FileExists(Folder + '\ardia-webui-files.txt') and not WebUiListed;
  if WebUiUnread then
    Log('Retired shell: ardia-webui-files.txt could not be read, so it stays for the next install');
  ExtractTemporaryFile('retired-shell.txt');
  if not LoadStringsFromFile(ExpandConstant('{tmp}\retired-shell.txt'), Entries) then
  begin
    Log('Retired shell: the retired file list could not be read');
    Exit;
  end;
  Removed := TStringList.Create;
  Kept := TStringList.Create;
  try
    ReadKeptFiles(Kept);
    for I := 0 to GetArrayLength(Entries) - 1 do
    begin
      Entry := Trim(Entries[I]);
      if CompareText(Entry, 'ardia-webui-files.txt') = 0 then
        Log('Retired shell: ardia-webui-files.txt goes once the files it lists are removed or recorded')
      else if InList(Kept, Entry) then
        Log('Retired shell: ' + Entry + ' is kept, so it stays')
      else if ExactEntryValid(Entry) then
        RemoveOwnedFile(Folder, Entry, Removed, Failed)
      else if OwnedEntryValid(Entry) and (Copy(Entry, 1, 2) = '*\') then
        RemoveInEachFolder(Folder, Copy(Entry, 3, Length(Entry) - 2), Kept, Removed, Failed)
      else if Entry <> '' then
        Log('Retired shell: ignored the entry ' + Entry);
    end;
    if WebUiListed then
      for I := 0 to GetArrayLength(WebUiOwned) - 1 do
      begin
        Entry := Trim(WebUiOwned[I]);
        if (CompareText(Copy(Entry, 1, 9), 'ardia-ui\') = 0) and ExactEntryValid(Entry) and not InList(Kept, Entry) then
          RemoveOwnedFile(Folder, Entry, Removed, Failed);
      end;
    RemoveEmptyFolders(Folder, Removed);
    Result := not WebUiUnread;
  finally
    Removed.Free;
    Kept.Free;
  end;
  if DirExists(Folder + '\ardia-ui') and not IsReparsePoint(Folder + '\ardia-ui') and not RemoveDir(Folder + '\ardia-ui') then
    Log('Retired shell: ardia-ui still holds files no earlier install recorded, so it stays');
end;

function RemoveStaleOwnFiles(Folder: String; Failed: TStringList): Boolean;
var
  Manifest, Entry: String;
  Current: TArrayOfString;
  Kept, Removed: TStringList;
  I: Integer;
begin
  Result := False;
  if not PreviousOwnFound then Exit;
  Manifest := 'ardia-{#Shell}-files.txt';
  if not ReadManifest(Folder, Manifest, Current) then
  begin
    Log('Own files: the new ' + Manifest + ' could not be read safely, so files the last build shipped stay');
    Exit;
  end;
  Kept := TStringList.Create;
  Removed := TStringList.Create;
  try
    for I := 0 to GetArrayLength(Current) - 1 do
      Kept.Add(Trim(Current[I]));
    for I := 0 to GetArrayLength(PreviousOwn) - 1 do
    begin
      Entry := Trim(PreviousOwn[I]);
      if I < Kept.Count then
        if CompareText(Kept[I], Entry) = 0 then Continue;
      if ExactEntryValid(Entry) and not InList(Kept, Entry) then
        RemoveOwnedFile(Folder, Entry, Removed, Failed);
    end;
    RemoveEmptyFolders(Folder, Removed);
    Result := True;
  finally
    Kept.Free;
    Removed.Free;
  end;
end;

procedure NoteInstalledShells;
var
  Folder: String;
begin
  Folder := ExpandConstant('{app}');
  PreviousOwnFound := ReadManifest(Folder, 'ardia-{#Shell}-files.txt', PreviousOwn);
  if not PreviousOwnFound then SetArrayLength(PreviousOwn, 0);
  AddPendingOwnFiles;
end;

procedure RemoveFilesNoLongerShipped;
var
  Folder: String;
  Failed: TStringList;
  StaleChecked, RetiredChecked: Boolean;
begin
  Folder := ExpandConstant('{app}');
  if not FileExists(Folder + '\{#ShellMarker}') then
  begin
    Log('Owned files: {#ShellMarker} is not installed, so no file is removed');
    Exit;
  end;
  if IsReparsePoint(Folder) then
  begin
    Log('Owned files: ' + Folder + ' is a link, so no file is removed');
    Exit;
  end;
  Failed := TStringList.Create;
  try
    StaleChecked := RemoveStaleOwnFiles(Folder, Failed);
    RetiredChecked := RemoveRetiredShell(Folder, Failed);
    if StaleChecked then
      RegDeleteValue(HKCU, PendingOwnKey, PendingOwnValue);
    if not KeepOwnership(Folder + '\ardia-{#Shell}-files.txt', Failed) then
      Log('Retired shell: the files left behind went unrecorded, so ardia-webui-files.txt stays to name them next time')
    else if RetiredChecked and FileExists(Folder + '\ardia-webui-files.txt') and PathWithoutLinks(Folder, 'ardia-webui-files.txt') then
      if not DeleteFile(Folder + '\ardia-webui-files.txt') then
        Log('Retired shell: could not remove ardia-webui-files.txt');
  finally
    Failed.Free;
  end;
end;

#endif

procedure CurStepChanged(CurStep: TSetupStep);
begin
  Installing := CurStep = ssInstall;
  if SwapRefused then Exit;
#ifdef RetiredList
  if CurStep = ssInstall then
    NoteInstalledShells
  else if CurStep = ssPostInstall then
    RemoveFilesNoLongerShipped;
#endif
  if CurStep = ssPostInstall then
    UpdateLoginItems;
end;

procedure TakeCommandOffPath(Folder, EnvironmentKey: String);
var
  Marker, Rest, Piece, Kept: String;
  At: Integer;
  Found: Boolean;
begin
  Marker := Folder + '\.on-path';
  if not FileExists(Marker) then Exit;
  if RegQueryStringValue(HKCU, EnvironmentKey, 'Path', Rest) then
  begin
    Found := False;
    Kept := '';
    Rest := Rest + ';';
    while Rest <> '' do
    begin
      At := Pos(';', Rest);
      Piece := Copy(Rest, 1, At - 1);
      Delete(Rest, 1, At);
      if CompareText(RemoveBackslash(Piece), Folder) = 0 then
        Found := True
      else
        Kept := Kept + Piece + ';';
    end;
    Delete(Kept, Length(Kept), 1);
    if Found then
      RegWriteExpandStringValue(HKCU, EnvironmentKey, 'Path', Kept);
  end;
  DeleteFile(Marker);
end;

procedure DeinitializeSetup;
begin
  if not Installing or SwapRefused or not RelaunchAsked or not VersionComplete then Exit;
  Log('Setup stopped before all new files were unpacked, so the installed Ardia stays');
  ReopenAfterBlock(-1);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
  begin
    if LoginItemLaunchesThisArdia('{#LoginItemName}') then
      ForgetLoginItem('{#LoginItemName}');
    if LoginItemLaunchesThisArdia('{#RetiredLoginItemName}') then
      ForgetLoginItem('{#RetiredLoginItemName}');
    RegDeleteValue(HKCU, PendingOwnKey, PendingOwnValue);
    RegDeleteKeyIfEmpty(HKCU, PendingOwnKey);
    RegDeleteKeyIfEmpty(HKCU, PendingOwnParentKey);
    TakeCommandOffPath(ExpandConstant('{localappdata}\Ardia\bin'), 'Environment');
  end;
end;
