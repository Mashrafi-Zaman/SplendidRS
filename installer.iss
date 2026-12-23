[Setup]
AppId={{D92E7A51-4B18-4C33-8F92-6A1E9C04B712}
AppName=SplendidRS
AppVersion=2.0.8
AppPublisher=SplendidRS
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DefaultDirName={autopf}\SplendidRS
DefaultGroupName=SplendidRS
AllowNoIcons=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
CloseApplications=no
OutputDir=dist
OutputBaseFilename=setup
SetupIconFile=assets\splendid.ico
UninstallDisplayIcon={app}\SplendidRS.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "dist\SplendidRS.exe"; DestDir: "{app}"; DestName: "SplendidRS.exe"; Flags: ignoreversion

[Icons]
Name: "{group}\SplendidRS"; Filename: "{app}\SplendidRS.exe"; IconFilename: "{app}\SplendidRS.exe"; IconIndex: 0
Name: "{group}\{cm:UninstallProgram,SplendidRS}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\SplendidRS"; Filename: "{app}\SplendidRS.exe"; IconFilename: "{app}\SplendidRS.exe"; IconIndex: 0; Tasks: desktopicon

[Run]
Filename: "{app}\SplendidRS.exe"; Description: "{cm:LaunchProgram,SplendidRS}"; Flags: nowait postinstall skipifsilent shellexec

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "SplendidRS"; Flags: uninsdeletevalue dontcreatekey

[Code]
procedure StopRunningSplendidRS();
var
  ResultCode: Integer;
  Tries: Integer;
begin
  for Tries := 1 to 3 do
  begin
    Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM SplendidRS.exe /T', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
    if ResultCode <> 0 then
      Break;
    Sleep(300);
  end;
  Sleep(300);
end;

function XmlEscape(const S: String): String;
begin
  Result := S;
  StringChangeEx(Result, '&', '&amp;', True);
  StringChangeEx(Result, '<', '&lt;', True);
  StringChangeEx(Result, '>', '&gt;', True);
  StringChangeEx(Result, '"', '&quot;', True);
  StringChangeEx(Result, '''', '&apos;', True);
end;

function SaveStringAsUtf16LE(const FileName, Content: String): Boolean;
var
  Bytes: AnsiString;
  I, Code, Pos: Integer;
begin
  SetLength(Bytes, 2 + Length(Content) * 2);
  Bytes[1] := Chr($FF);
  Bytes[2] := Chr($FE);
  Pos := 3;
  for I := 1 to Length(Content) do
  begin
    Code := Ord(Content[I]);
    Bytes[Pos] := Chr(Code and $FF);
    Bytes[Pos + 1] := Chr((Code shr 8) and $FF);
    Pos := Pos + 2;
  end;
  Result := SaveStringToFile(FileName, Bytes, False);
end;

function BuildTaskXml(const AppExePath: String): String;
var
  EscapedExe: String;
  EscapedDir: String;
begin
  EscapedExe := XmlEscape(AppExePath);
  EscapedDir := XmlEscape(ExtractFileDir(AppExePath));
  Result :=
    '<?xml version="1.0" encoding="UTF-16"?>' + #13#10 +
    '<Task version="1.4" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">' + #13#10 +
    '  <RegistrationInfo>' + #13#10 +
    '    <Description>Restore SplendidRS display colour settings after sign-in, sleep/wake, and session unlock.</Description>' + #13#10 +
    '  </RegistrationInfo>' + #13#10 +
    '  <Triggers>' + #13#10 +
    '    <LogonTrigger>' + #13#10 +
    '      <Enabled>true</Enabled>' + #13#10 +
    '      <Delay>PT10S</Delay>' + #13#10 +
    '    </LogonTrigger>' + #13#10 +
    '    <EventTrigger>' + #13#10 +
    '      <Enabled>true</Enabled>' + #13#10 +
    '      <Subscription>&lt;QueryList&gt;&lt;Query Id="0" Path="System"&gt;&lt;Select Path="System"&gt;*[System[Provider[@Name=''Microsoft-Windows-Power-Troubleshooter''] and EventID=1]]&lt;/Select&gt;&lt;/Query&gt;&lt;/QueryList&gt;</Subscription>' + #13#10 +
    '      <Delay>PT5S</Delay>' + #13#10 +
    '    </EventTrigger>' + #13#10 +
    '    <SessionStateChangeTrigger>' + #13#10 +
    '      <Enabled>true</Enabled>' + #13#10 +
    '      <Delay>PT2S</Delay>' + #13#10 +
    '      <StateChange>SessionUnlock</StateChange>' + #13#10 +
    '    </SessionStateChangeTrigger>' + #13#10 +
    '  </Triggers>' + #13#10 +
    '  <Principals>' + #13#10 +
    '    <Principal id="Author">' + #13#10 +
    '      <GroupId>S-1-5-32-545</GroupId>' + #13#10 +
    '      <RunLevel>LeastPrivilege</RunLevel>' + #13#10 +
    '    </Principal>' + #13#10 +
    '  </Principals>' + #13#10 +
    '  <Settings>' + #13#10 +
    '    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>' + #13#10 +
    '    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>' + #13#10 +
    '    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>' + #13#10 +
    '    <AllowHardTerminate>true</AllowHardTerminate>' + #13#10 +
    '    <StartWhenAvailable>false</StartWhenAvailable>' + #13#10 +
    '    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>' + #13#10 +
    '    <AllowStartOnDemand>true</AllowStartOnDemand>' + #13#10 +
    '    <Enabled>true</Enabled>' + #13#10 +
    '    <Hidden>true</Hidden>' + #13#10 +
    '    <RunOnlyIfIdle>false</RunOnlyIfIdle>' + #13#10 +
    '    <WakeToRun>false</WakeToRun>' + #13#10 +
    '    <ExecutionTimeLimit>PT2M</ExecutionTimeLimit>' + #13#10 +
    '    <Priority>7</Priority>' + #13#10 +
    '  </Settings>' + #13#10 +
    '  <Actions Context="Author">' + #13#10 +
    '    <Exec>' + #13#10 +
    '      <Command>' + EscapedExe + '</Command>' + #13#10 +
    '      <Arguments>--restore</Arguments>' + #13#10 +
    '      <WorkingDirectory>' + EscapedDir + '</WorkingDirectory>' + #13#10 +
    '    </Exec>' + #13#10 +
    '  </Actions>' + #13#10 +
    '</Task>' + #13#10;
end;

procedure InstallScheduledTask();
var
  AppExe, XmlPath, CmdArgs: String;
  ErrorCode: Integer;
begin
  // Remove legacy HKCU Run entry (no elevation required).
  RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'SplendidRS');

  AppExe := ExpandConstant('{app}\SplendidRS.exe');
  XmlPath := ExpandConstant('{tmp}\SplendidRS-task.xml');
  if not SaveStringAsUtf16LE(XmlPath, BuildTaskXml(AppExe)) then
  begin
    SuppressibleMsgBox(
      'SplendidRS was installed, but the scheduled task XML could not be created. Automatic colour restore after sign-in, sleep, and unlock was not enabled.',
      mbError, MB_OK, IDOK
    );
    Exit;
  end;

  // One elevated UAC prompt: remove legacy "SplendidRS Wake" task and register "SplendidRS".
  CmdArgs := '/C ""' + ExpandConstant('{sys}\schtasks.exe') + '" /Delete /TN "SplendidRS Wake" /F >nul 2>&1 & "' +
             ExpandConstant('{sys}\schtasks.exe') + '" /Create /TN "SplendidRS" /XML "' + XmlPath + '" /F"';
  if not ShellExec('runas', ExpandConstant('{sys}\cmd.exe'), CmdArgs, '', SW_HIDE, ewWaitUntilTerminated, ErrorCode) then
  begin
    SuppressibleMsgBox(
      'Administrator permission was declined, so the SplendidRS scheduled task was not created.' + #13#10 +
      'SplendidRS is still installed and works normally, but automatic colour restore after sign-in, sleep, and unlock is disabled until you reinstall and accept the prompt.',
      mbInformation, MB_OK, IDOK
    );
  end
  else if ErrorCode <> 0 then
  begin
    SuppressibleMsgBox(
      'SplendidRS was installed, but creating the scheduled task failed (exit code ' + IntToStr(ErrorCode) + ').' + #13#10 +
      'Automatic colour restore after sign-in, sleep, and unlock is disabled.',
      mbError, MB_OK, IDOK
    );
  end;

  DeleteFile(XmlPath);
end;

procedure RemoveScheduledTask();
var
  CmdArgs: String;
  ErrorCode: Integer;
begin
  CmdArgs := '/C ""' + ExpandConstant('{sys}\schtasks.exe') + '" /Delete /TN "SplendidRS" /F >nul 2>&1 & "' +
             ExpandConstant('{sys}\schtasks.exe') + '" /Delete /TN "SplendidRS Wake" /F >nul 2>&1"';
  if not ShellExec('runas', ExpandConstant('{sys}\cmd.exe'), CmdArgs, '', SW_HIDE, ewWaitUntilTerminated, ErrorCode) then
  begin
    SuppressibleMsgBox(
      'Could not remove the SplendidRS scheduled task because administrator permission was declined. You can delete it manually in Task Scheduler.',
      mbInformation, MB_OK, IDOK
    );
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  StopRunningSplendidRS();
  Result := '';
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    InstallScheduledTask();
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  AppExe: String;
  ResultCode: Integer;
begin
  if CurUninstallStep = usUninstall then
  begin
    StopRunningSplendidRS();
    AppExe := ExpandConstant('{app}\SplendidRS.exe');
    if FileExists(AppExe) then
      Exec(AppExe, '--reset', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
    RemoveScheduledTask();
  end;
end;
