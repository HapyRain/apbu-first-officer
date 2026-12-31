; APBU First Officer Inno Setup 6.5+ script. Build with:  ISCC.exe packaging\installer.iss
; Expects a release build at target\release\apbu-first-officer.exe (see packaging\build_release.ps1).
; Uses the bundled packaging\ChineseSimplified.isl (no extra Inno Setup language pack required).

#define MyAppName "APBU First Officer"
#ifndef MyAppVersion
  #define MyAppVersion "1.1.0-dev"
#endif
#define MyAppExeName "apbu-first-officer.exe"

[Setup]
AppId={{B6F7C2D4-3A51-4E0B-9C7D-7A1E5F0D4C21}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher=HapyRain
AppPublisherURL=https://github.com/HapyRain
AppSupportURL=https://github.com/HapyRain/apbu-first-officer/issues
AppUpdatesURL=https://github.com/HapyRain/apbu-first-officer/releases
DefaultDirName={localappdata}\Programs\APBU First Officer
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
AppMutex=Local\APBUFirstOfficer_SingleInstance_v1,Local\APBUFirstOfficer_ReplayInstance_v1
SetupIconFile=..\assets\icons\apbu_first_officer.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
OutputDir=..\dist
OutputBaseFilename=APBU-First-Officer-v{#MyAppVersion}-win64-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
; SignTool placeholder: uncomment after configuring a code-signing certificate.
; SignTool=signtool $f
; SignedUninstaller=yes

[Languages]
; Bundled Simplified Chinese messages (from jrsoftware/issrc, for Inno Setup 6.5.0+).
; Referenced relative to this script so a stock Inno Setup 6 install needs no extra setup.
Name: "chinesesimplified"; MessagesFile: "ChineseSimplified.isl"

[Tasks]
Name: "desktopicon"; Description: "创建桌面快捷方式"; GroupDescription: "附加任务："; Flags: checkedonce
Name: "launchonstartup"; Description: "开机自动启动（静默驻留系统托盘）"; GroupDescription: "附加任务："; Flags: unchecked

[Files]
Source: "..\target\release\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\assets\earcons\*"; DestDir: "{app}\assets\earcons"; Flags: ignoreversion recursesubdirs createallsubdirs skipifsourcedoesntexist
Source: "..\assets\voicepacks\*"; DestDir: "{app}\assets\voicepacks"; Excludes: "build_lock.json"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "..\README.md"; DestDir: "{app}"; DestName: "README.txt"; Flags: ignoreversion
Source: "..\LICENSE*"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\THIRD_PARTY_LICENSES.md"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"
Name: "{group}\卸载 {#MyAppName}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "APBUFirstOfficer"; \
  ValueData: """{app}\{#MyAppExeName}"" --silent"; Flags: uninsdeletevalue; Tasks: launchonstartup

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "立即启动 {#MyAppName}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
; Remove the Run key even if the user enabled launch-on-startup from inside the app settings.
Filename: "{cmd}"; Parameters: "/C reg delete ""HKCU\Software\Microsoft\Windows\CurrentVersion\Run"" /v APBUFirstOfficer /f"; Flags: runhidden; RunOnceId: "RemoveRunKey"

[Code]
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  ConfigDir: String;
  LocalDataDir: String;
begin
  if CurUninstallStep = usPostUninstall then
  begin
    ConfigDir := ExpandConstant('{userappdata}\APBUFirstOfficer');
    LocalDataDir := ExpandConstant('{localappdata}\APBUFirstOfficer');
    if DirExists(ConfigDir) or DirExists(LocalDataDir) then
    begin
      if MsgBox('是否同时删除用户配置文件 (config.toml)、日志与缓存数据？', mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
      begin
        if DirExists(ConfigDir) then
          DelTree(ConfigDir, True, True, True);
        if DirExists(LocalDataDir) then
          DelTree(LocalDataDir, True, True, True);
      end;
    end;
  end;
end;
