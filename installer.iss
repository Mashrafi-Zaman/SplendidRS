[Setup]
AppId={{D92E7A51-4B18-4C33-8F92-6A1E9C04B712}
AppName=SplendidRS
AppVersion=2.0.0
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

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  StopRunningSplendidRS();
  Result := '';
end;

function InitializeUninstall(): Boolean;
begin
  StopRunningSplendidRS();
  Result := True;
end;
