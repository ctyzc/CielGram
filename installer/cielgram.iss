; Windows installer. Build after "cargo build --release" and "python tools/third_party.py":
;   ISCC.exe /DVersion=0.1.0 installer\cielgram.iss
; The result is installer\out\cielgram-setup-v0.1.0.exe.

#ifndef Version
  #error Pass the version: /DVersion=X.Y.Z
#endif
; The defines below are overridden only to test the installer beside a real install.
#ifndef AppGuid
  #define AppGuid "6AEE068E-E575-4955-9752-F98E8021CA52"
#endif
#ifndef ExeSource
  #define ExeSource "..\target\release\cielgram.exe"
#endif
#ifndef DataDir
  #define DataDir "{userappdata}\CielGram"
#endif
; The data folder of earlier builds: it is renamed to DataDir.
#ifndef OldDataDir
  #define OldDataDir "{userappdata}\cielgram-rs"
#endif
#ifndef ProgramsDir
  #define ProgramsDir "{autoprograms}"
#endif
#ifndef DesktopDir
  #define DesktopDir "{autodesktop}"
#endif

; The program lives in the folder that holds its data. LegacyDir and PreviousDir are
; where earlier builds put it: it is moved from there.
#ifndef HomeDir
  #define HomeDir DataDir
#endif
#ifndef LegacyDir
  #define LegacyDir "{localappdata}\Programs\cielgram-rs"
#endif
#ifndef PreviousDir
  #define PreviousDir "{localappdata}\Programs\cielgram"
#endif
#ifndef SetupName
  #define SetupName "cielgram-setup-v" + Version
#endif
; The registry keys cielgram writes itself (start with Windows, tg:// links).
#ifndef UserKeys
  #define UserKeys "Software"
#endif
#ifndef StartupDir
  #define StartupDir "{userstartup}"
#endif
#ifndef TaskbarDir
  #define TaskbarDir "{userappdata}\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar"
#endif

[Setup]
AppId={{{#AppGuid}}
AppName=CielGram
UninstallDisplayName=CielGram
AppVersion={#Version}
AppPublisher=CielGram
AppPublisherURL=https://github.com/ctyzc/cielgram
; Per user, no administrator rights: the app can then update itself.
PrivilegesRequired=lowest
DefaultDirName={#HomeDir}
DisableDirPage=yes
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=out
OutputBaseFilename={#SetupName}
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\CielGram.exe
CloseApplications=force
RestartApplications=no
; The uninstaller looks for it: run beside Setup, it would leave the new files behind.
SetupMutex=CielGram-setup-{#AppGuid}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "ru"; MessagesFile: "compiler:Languages\Russian.isl"

[CustomMessages]
en.DeleteData=Also delete your CielGram data (the Telegram login, settings and cache)?%n%n%1%n%nA portable copy of CielGram on this computer uses the same folder. Choose "No" to keep it.
ru.DeleteData=Удалить и ваши данные CielGram (вход в Telegram, настройки, кэш)?%n%n%1%n%nЭтой же папкой пользуется портативная копия CielGram на этом компьютере. «Нет» сохранит данные.
en.OldLink=CielGram (old)
ru.OldLink=CielGram (старый)
en.CloseToMove=CielGram is still running and holds its data folder. Quit it (also from the tray icon), then run Setup again. Nothing was changed.
ru.CloseToMove=CielGram ещё работает и держит папку с данными. Закройте его (и значок в трее тоже) и запустите установку снова. Ничего не изменено.
en.CloseFirst=CielGram is still running. Quit it (also from the tray icon), then try again.
ru.CloseFirst=CielGram ещё работает. Закройте его (и значок в трее тоже), затем повторите.
en.UpdateFailed=CielGram could not be updated. The previous version stays and will open now. Try the update again later.
ru.UpdateFailed=Не удалось обновить CielGram. Прежняя версия осталась и сейчас откроется. Попробуйте обновить ещё раз позже.
en.SetupRunning=CielGram is being installed or updated right now. Wait for it to finish, then try again.
ru.SetupRunning=Сейчас идёт установка или обновление CielGram. Дождитесь окончания и повторите.

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "{#ExeSource}"; DestDir: "{app}"; DestName: "CielGram.exe"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\THIRD_PARTY_LICENSES.txt"; DestDir: "{app}"; Flags: ignoreversion

[InstallDelete]
; Shortcuts of earlier builds, which were called cielgram-rs.
Type: files; Name: "{#ProgramsDir}\cielgram-rs.lnk"
Type: files; Name: "{#DesktopDir}\cielgram-rs.lnk"

[UninstallDelete]
; Installers downloaded by the in-app update.
Type: filesandordirs; Name: "{%TEMP}\CielGram\update"

; NoIcons: for installer tests, so no shortcut is left behind.
#ifndef NoIcons
[Icons]
Name: "{#ProgramsDir}\CielGram"; Filename: "{app}\CielGram.exe"
Name: "{#DesktopDir}\CielGram"; Filename: "{app}\CielGram.exe"; Tasks: desktopicon
#endif

[Run]
Filename: "{app}\CielGram.exe"; Description: "{cm:LaunchProgram,CielGram}"; Flags: nowait postinstall skipifsilent
; The in-app update runs silently and passes /UPDATE=1: start the app again.
Filename: "{app}\CielGram.exe"; Flags: nowait; Check: IsUpdate

[Code]
var
  // For the in-app update: where the program is, and whether the new files got there.
  Home: String;
  Installed: Boolean;

function IsUpdate: Boolean;
begin
  Result := ExpandConstant('{param:UPDATE|0}') = '1';
end;

function HasSwitch(Name: String): Boolean;
var
  I: Integer;
begin
  Result := False;
  for I := 1 to ParamCount do
    if CompareText(ParamStr(I), Name) = 0 then
      Result := True;
end;

// The in-app update shows no window. Copies up to build 18 start Setup with /SILENT, which
// still draws a progress window: Setup then starts itself again with /VERYSILENT.
function InitializeSetup: Boolean;
var
  I, Code: Integer;
  Args, One: String;
begin
  Result := True;
  if not IsUpdate or HasSwitch('/VERYSILENT') then
    Exit;
  Args := '/VERYSILENT';
  for I := 1 to ParamCount do
  begin
    One := ParamStr(I);
    // /SL5= is Setup's own note to itself.
    if (CompareText(One, '/SILENT') <> 0) and (Pos('/SL5=', Uppercase(One)) <> 1) then
      Args := Args + ' "' + One + '"';
  end;
  // If it does not start, this one goes on, with its window.
  if Exec(ExpandConstant('{srcexe}'), Args, '', SW_SHOWNORMAL, ewNoWait, Code) then
    Result := False
  // Refused to start itself directly: cmd can, and answers whether it did.
  else if Exec(ExpandConstant('{cmd}'), '/c "start "" "' + ExpandConstant('{srcexe}') + '" ' + Args + '"', '',
    SW_HIDE, ewWaitUntilTerminated, Code) then
    Result := Code <> 0;
  if not Result then
    Installed := True;
end;

// A running exe cannot be opened for writing. Uninstalling then would leave it behind.
function CanWrite(Exe: String): Boolean;
var
  Probe: TFileStream;
begin
  try
    Probe := TFileStream.Create(Exe, fmOpenReadWrite or fmShareDenyNone);
    Probe.Free;
    Result := True;
  except
    Result := False;
  end;
end;

function SameDir(A, B: String): Boolean;
begin
  Result := CompareText(RemoveBackslashUnlessRoot(A), RemoveBackslashUnlessRoot(B)) = 0;
end;

function LegacyExe: String;
begin
  Result := ExpandConstant('{#LegacyDir}\cielgram.exe');
end;

function PreviousExe: String;
begin
  Result := ExpandConstant('{#PreviousDir}\cielgram.exe');
end;

// A copy of ours in a folder an earlier build used. A folder with tdata belongs to another
// Telegram client, which keeps its login there: it is not touched.
function Leaving(Dir: String): Boolean;
begin
  Result := not SameDir(ExpandConstant('{app}'), Dir)
    and (FileExists(Dir + '\cielgram.exe') or FileExists(Dir + '\unins000.exe'))
    and not DirExists(Dir + '\tdata');
end;

// The previous folder is offered again by default, and the in-app update of 0.2 passes it
// in /DIR: both move to the data folder.
procedure InitializeWizard;
var
  Chosen: String;
begin
  Chosen := WizardForm.DirEdit.Text;
  if SameDir(Chosen, ExpandConstant('{#LegacyDir}')) or SameDir(Chosen, ExpandConstant('{#PreviousDir}'))
    or SameDir(Chosen, ExpandConstant('{#OldDataDir}')) then
    WizardForm.DirEdit.Text := ExpandConstant('{#HomeDir}');
end;

procedure RegisterExtraCloseApplicationsResources;
begin
  if Leaving(ExpandConstant('{#LegacyDir}')) and FileExists(LegacyExe) then
    RegisterExtraCloseApplicationsResource(False, LegacyExe);
  if Leaving(ExpandConstant('{#PreviousDir}')) and FileExists(PreviousExe) then
    RegisterExtraCloseApplicationsResource(False, PreviousExe);
end;

// Repoints a folder's shortcuts from one exe to another.
procedure Retarget(Dir, From, Dest: String);
var
  Found: TFindRec;
  Shell, Shortcut: Variant;
begin
  if not FindFirst(Dir + '\*.lnk', Found) then
    Exit;
  try
    Shell := CreateOleObject('WScript.Shell');
    repeat
      try
        Shortcut := Shell.CreateShortcut(Dir + '\' + Found.Name);
        if CompareText(Shortcut.TargetPath, From) = 0 then
        begin
          Shortcut.TargetPath := Dest;
          Shortcut.WorkingDirectory := ExtractFileDir(Dest);
          Shortcut.IconLocation := Dest + ',0';
          Shortcut.Save;
        end;
      except
        Log('Could not repoint ' + Found.Name + ': ' + GetExceptionMessage);
      end;
    until not FindNext(Found);
  finally
    FindClose(Found);
  end;
end;

procedure RetargetAll(From, Dest: String);
begin
  Retarget(ExpandConstant('{#ProgramsDir}'), From, Dest);
  Retarget(ExpandConstant('{#DesktopDir}'), From, Dest);
  Retarget(ExpandConstant('{#StartupDir}'), From, Dest);
  Retarget(ExpandConstant('{#TaskbarDir}'), From, Dest);
end;

// Repoints a registry value that starts the old exe.
procedure RepointValue(Key, Name, From, Dest: String);
var
  Value: String;
  At: Integer;
begin
  if not RegQueryStringValue(HKCU, Key, Name, Value) then
    Exit;
  At := Pos(Lowercase(From), Lowercase(Value));
  if At = 0 then
    Exit;
  Delete(Value, At, Length(From));
  Insert(Dest, Value, At);
  RegWriteStringValue(HKCU, Key, Name, Value);
end;

procedure RepointRegistry(From, Dest: String);
begin
  RepointValue('{#UserKeys}\Microsoft\Windows\CurrentVersion\Run', 'cielgram', From, Dest);
  RepointValue('{#UserKeys}\Classes\tg\shell\open\command', '', From, Dest);
  RepointValue('{#UserKeys}\Classes\tg\DefaultIcon', '', From, Dest);
end;

// Whether a folder holds anything besides the program's own files (the list is also in
// src/datadir.rs).
function HoldsData(Dir: String): Boolean;
var
  Found: TFindRec;
  Name: String;
begin
  Result := False;
  if not FindFirst(Dir + '\*', Found) then
    Exit;
  try
    repeat
      Name := Lowercase(Found.Name);
      if (Name <> '.') and (Name <> '..') and (Name <> 'cielgram.exe') and (Name <> 'readme.md')
        and (Name <> 'license') and (Name <> 'third_party_licenses.txt')
        and (Pos('unins', Name) <> 1) and (Pos('cielgram.exe.', Name) <> 1) then
        Result := True;
    until Result or not FindNext(Found);
  finally
    FindClose(Found);
  end;
end;

// Renames the data folder of earlier builds, before anything is written into the new one.
// One rename: it either moves everything or changes nothing.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Old, Data, Aside: String;
  N, Tries: Integer;
begin
  Result := '';
  Home := ExpandConstant('{app}');
  Old := ExpandConstant('{#OldDataDir}');
  Data := ExpandConstant('{#DataDir}');
  if not DirExists(Old) then
    Exit;
  if DirExists(Data) then
  begin
    // Data in the new folder wins, and the old one stays as it is.
    if HoldsData(Data) or not HoldsData(Old) then
      Exit;
    Aside := Data + '.empty';
    N := 0;
    while DirExists(Aside) do
    begin
      N := N + 1;
      Aside := Data + '.empty' + IntToStr(N);
    end;
    if not RenameFile(Data, Aside) then
    begin
      Result := CustomMessage('CloseToMove');
      Exit;
    end;
  end;
  for Tries := 1 to 10 do
  begin
    if RenameFile(Old, Data) then
    begin
      RetargetAll(Old + '\cielgram.exe', Data + '\CielGram.exe');
      RepointRegistry(Old + '\cielgram.exe', Data + '\CielGram.exe');
      Exit;
    end;
    Sleep(500);
  end;
  Result := CustomMessage('CloseToMove');
end;

// Shortcuts written as "cielgram" keep that spelling when written over: rename them first.
procedure Respell(Dir: String);
begin
  RenameFile(Dir + '\cielgram.lnk', Dir + '\CielGram.lnk');
end;

// Another program's "cielgram" shortcut is renamed, not overwritten.
procedure KeepOtherLink(Dir: String);
var
  Link, Kept: String;
  Shell, Shortcut: Variant;
begin
  Link := Dir + '\CielGram.lnk';
  Kept := Dir + '\' + CustomMessage('OldLink') + '.lnk';
  if not FileExists(Link) or FileExists(Kept) then
    Exit;
  try
    Shell := CreateOleObject('WScript.Shell');
    Shortcut := Shell.CreateShortcut(Link);
    if (CompareText(Shortcut.TargetPath, ExpandConstant('{app}\CielGram.exe')) <> 0)
      and (CompareText(Shortcut.TargetPath, LegacyExe) <> 0)
      and (CompareText(Shortcut.TargetPath, PreviousExe) <> 0) then
      RenameFile(Link, Kept);
  except
    Log('Could not read ' + Link + ': ' + GetExceptionMessage);
  end;
end;

// A program that is just closing, or a virus scanner reading the file, holds it for a
// moment: wait before saying it is in use.
function StaysInUse(Exe: String): Boolean;
var
  Tries: Integer;
begin
  Result := False;
  if not FileExists(Exe) then
    Exit;
  for Tries := 1 to 10 do
  begin
    if CanWrite(Exe) then
      Exit;
    Sleep(500);
  end;
  Result := True;
end;

// An old folder's entry in the list of installed apps, left by an installer with another AppId.
procedure ForgetEntry(Guid, Dir: String);
var
  Key, Where: String;
begin
  Key := 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{' + Guid + '}_is1';
  if RegQueryStringValue(HKCU, Key, 'InstallLocation', Where) and SameDir(Where, Dir) then
    RegDeleteKeyIncludingSubkeys(HKCU, Key);
end;

// Takes away our files from an old folder, so that no second copy is left. Anything else stays.
procedure RemoveOld(Dir: String);
var
  Exe, Now: String;
begin
  if not Leaving(Dir) then
    Exit;
  Exe := Dir + '\cielgram.exe';
  if StaysInUse(Exe) or (FileExists(Exe) and not DeleteFile(Exe)) then
  begin
    Log('The old copy is still in use and stays: ' + Exe);
    Exit;
  end;
  DeleteFile(Exe + '.old');
  DeleteFile(Dir + '\README.md');
  DeleteFile(Dir + '\LICENSE');
  DeleteFile(Dir + '\THIRD_PARTY_LICENSES.txt');
  DeleteFile(Dir + '\THIRD_PARTY_NOTICES.txt');
  DeleteFile(Dir + '\unins000.exe');
  DeleteFile(Dir + '\unins000.dat');
  RemoveDir(Dir);
  Now := ExpandConstant('{app}\CielGram.exe');
  RetargetAll(Exe, Now);
  RepointRegistry(Exe, Now);
  ForgetEntry('6AEE068E-E575-4955-9752-F98E8021CA52', Dir);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssInstall then
  begin
    Respell(ExpandConstant('{#ProgramsDir}'));
    Respell(ExpandConstant('{#DesktopDir}'));
    KeepOtherLink(ExpandConstant('{#ProgramsDir}'));
    if WizardIsTaskSelected('desktopicon') then
      KeepOtherLink(ExpandConstant('{#DesktopDir}'));
  end;
  // After the new files and shortcuts are there.
  if CurStep = ssPostInstall then
  begin
    Installed := True;
    RemoveOld(ExpandConstant('{#LegacyDir}'));
    RemoveOld(ExpandConstant('{#PreviousDir}'));
  end;
end;

function InUse: Boolean;
begin
  Result := StaysInUse(ExpandConstant('{app}\CielGram.exe'));
end;

function InitializeUninstall: Boolean;
begin
  Result := True;
  while Result and CheckForMutexes('CielGram-setup-{#AppGuid}') do
    Result := SuppressibleMsgBox(CustomMessage('SetupRunning'), mbError, MB_RETRYCANCEL, IDCANCEL) = IDRETRY;
  while Result and InUse do
    Result := SuppressibleMsgBox(CustomMessage('CloseFirst'), mbError, MB_RETRYCANCEL, IDCANCEL) = IDRETRY;
end;

// Autostart and tg:// links are written by the program itself when they are turned on in its
// settings. Entries of another copy or another Telegram client stay.
procedure ForgetWindowsEntries;
var
  Exe, Value: String;
begin
  Exe := Lowercase('"' + ExpandConstant('{app}\CielGram.exe') + '"');
  if RegQueryStringValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'cielgram', Value)
    and (Pos(Exe, Lowercase(Value)) = 1) then
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'cielgram');
  if RegQueryStringValue(HKCU, 'Software\Classes\tg\shell\open\command', '', Value)
    and (Pos(Exe, Lowercase(Value)) = 1) then
    RegDeleteKeyIncludingSubkeys(HKCU, 'Software\Classes\tg');
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Data: String;
begin
  if CurUninstallStep = usUninstall then
    ForgetWindowsEntries;
  if (CurUninstallStep <> usPostUninstall) or UninstallSilent then
    Exit;
  Data := ExpandConstant('{#DataDir}');
  if not DirExists(Data) then
    Exit;
  if SuppressibleMsgBox(FmtMessage(CustomMessage('DeleteData'), [Data]), mbConfirmation,
      MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES then
    DelTree(Data, True, True, True);
end;

// A silent update that failed says so and brings the old version back.
procedure DeinitializeSetup;
var
  Exe: String;
  Code: Integer;
begin
  if not IsUpdate or Installed or not HasSwitch('/VERYSILENT') then
    Exit;
  MsgBox(CustomMessage('UpdateFailed'), mbError, MB_OK);
  Exe := Home + '\CielGram.exe';
  if (Home = '') or not FileExists(Exe) then
    Exe := ExpandConstant('{#DataDir}\CielGram.exe');
  if not FileExists(Exe) then
    Exe := ExpandConstant('{#OldDataDir}\cielgram.exe');
  if not FileExists(Exe) then
    Exe := PreviousExe;
  if FileExists(Exe) then
    Exec(Exe, '', ExtractFileDir(Exe), SW_SHOWNORMAL, ewNoWait, Code);
end;

