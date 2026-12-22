#define MyAppName "BatTray"
#define MyAppVersion "2.21.1"
#define MyAppPublisher "MertBak"
#define MyAppURL "https://github.com/MertBak/battray"
#define MyAppExeName "BatTray.exe"

[Setup]
AppId={{8E2B6B7C-4F1D-4C2B-9A3E-7D5F2B1A0E91}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}/issues
AppUpdatesURL={#MyAppURL}/releases
DefaultDirName={localappdata}\Programs\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
LicenseFile=..\LICENSE
OutputDir=..\target\release
OutputBaseFilename=BatTray-Setup
SetupIconFile=..\assets\battray.ico
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
PrivilegesRequired=lowest
UninstallDisplayIcon={app}\{#MyAppExeName}
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "turkish"; MessagesFile: "compiler:Languages\Turkish.isl"
Name: "german"; MessagesFile: "compiler:Languages\German.isl"
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "french"; MessagesFile: "compiler:Languages\French.isl"
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"
Name: "japanese"; MessagesFile: "compiler:Languages\Japanese.isl"
Name: "korean"; MessagesFile: "compiler:Languages\Korean.isl"
Name: "polish"; MessagesFile: "compiler:Languages\Polish.isl"
Name: "portuguese"; MessagesFile: "compiler:Languages\Portuguese.isl"
Name: "brazilianportuguese"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
Name: "chinesesimplified"; MessagesFile: "compiler:Languages\ChineseSimplified.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "autostart"; Description: "Start BatTray automatically with Windows"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "..\target\release\battray.exe"; DestDir: "{app}"; DestName: "{#MyAppExeName}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon; Check: not IsBatTrayUpdate

[Registry]
Root: HKCU; Subkey: "Software\BatTray"; ValueType: dword; ValueName: "InstallerAutostartConfigured"; ValueData: "1"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "BatTray"; ValueData: """{app}\{#MyAppExeName}"""; Flags: uninsdeletevalue; Tasks: autostart; Check: not IsBatTrayUpdate

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent

[Code]
function IsBatTrayUpdate: Boolean;
begin
  Result := ExpandConstant('{param:BATTRAYUPDATE|0}') = '1';
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  RunValue: String;
  ExePath: String;
  RunKey: String;
begin
  if (CurStep = ssPostInstall) and not IsBatTrayUpdate and not WizardIsTaskSelected('autostart') then
  begin
    RunKey := 'Software\Microsoft\Windows\CurrentVersion\Run';
    ExePath := ExpandConstant('{app}\{#MyAppExeName}');
    if RegQueryStringValue(HKCU, RunKey, 'BatTray', RunValue) and
      ((CompareText(RunValue, ExePath) = 0) or (CompareText(RunValue, '"' + ExePath + '"') = 0)) then
      RegDeleteValue(HKCU, RunKey, 'BatTray');
  end;
end;
