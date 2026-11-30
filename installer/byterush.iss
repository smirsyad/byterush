; ByteRush installer (Inno Setup 6.7+). Build with scripts\build-installer.ps1, which passes
; the version and the path of the release exe.
;
; Installs per user by default (no admin prompt) into %LOCALAPPDATA%\Programs\ByteRush;
; "Install for all users" is offered and then uses Program Files.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
; Numeric version for the file properties; AppVersion may carry a label (e.g. 0.1.3-preview.1).
#ifndef FileVersion
  #define FileVersion AppVersion
#endif
#ifndef ExePath
  #error Pass /DExePath=<path to the release byterush.exe>
#endif

#define AppName "ByteRush"
#define AppExe "ByteRush.exe"
#define RepoUrl "https://github.com/smirsyad/byterush"
; Must match APP_ID in src/notify.rs so notifications and taskbar grouping use the shortcut.
#define AppUserModelId "ByteRush.DownloadManager"

[Setup]
; Never change AppId: upgrades and uninstall find earlier installs through it.
AppId={{8516E966-0233-4994-9DFF-8F6D7EFE10D9}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=smirsyad
AppPublisherURL={#RepoUrl}
AppSupportURL={#RepoUrl}/issues
AppUpdatesURL={#RepoUrl}/releases
AppCopyright=Copyright (c) 2026 smirsyad
VersionInfoVersion={#FileVersion}
VersionInfoDescription={#AppName} Setup

DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
DisableWelcomePage=no
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
UsedUserAreasWarning=no
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0

OutputDir=..\dist
OutputBaseFilename=ByteRush-{#AppVersion}-setup-x64
Compression=lzma2/ultra64
SolidCompression=yes

SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName}
WizardStyle=modern dynamic
WizardImageFile=art\wizard-100.png,art\wizard-200.png
WizardImageFileDynamicDark=art\wizard-100.png,art\wizard-200.png
WizardSmallImageFile=art\small-100.png,art\small-200.png
WizardSmallImageFileDynamicDark=art\small-100.png,art\small-200.png
ShowLanguageDialog=auto

; A running ByteRush is asked to save and quit in [Code] first; the Restart Manager is the
; fallback (the app also saves and exits on its session-end message).
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "indonesian"; MessagesFile: "languages\Indonesian.isl"
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "german"; MessagesFile: "compiler:Languages\German.isl"
Name: "french"; MessagesFile: "compiler:Languages\French.isl"
Name: "chinesesimplified"; MessagesFile: "languages\ChineseSimplified.isl"
Name: "japanese"; MessagesFile: "compiler:Languages\Japanese.isl"

[CustomMessages]
english.RemoveData=Also delete your ByteRush download list and settings?%n%nFiles you downloaded are kept.
indonesian.RemoveData=Hapus juga daftar unduhan dan pengaturan ByteRush?%n%nBerkas yang sudah diunduh tetap disimpan.
spanish.RemoveData=¿Eliminar también la lista de descargas y la configuración de ByteRush?%n%nLos archivos descargados se conservan.
german.RemoveData=Auch die Downloadliste und die Einstellungen von ByteRush löschen?%n%nHeruntergeladene Dateien bleiben erhalten.
french.RemoveData=Supprimer aussi la liste des téléchargements et les réglages de ByteRush ?%n%nLes fichiers téléchargés sont conservés.
chinesesimplified.RemoveData=同时删除 ByteRush 的下载列表和设置吗？%n%n已下载的文件会保留。
japanese.RemoveData=ByteRush のダウンロード一覧と設定も削除しますか？%n%nダウンロードしたファイルは削除されません。

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#ExePath}"; DestDir: "{app}"; DestName: "{#AppExe}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
; Opened from Settings > About (scripts\gen-third-party-licenses.py writes it).
Source: "..\THIRD-PARTY-LICENSES.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"; AppUserModelID: "{#AppUserModelId}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; AppUserModelID: "{#AppUserModelId}"; Tasks: desktopicon
; Explorer's Send to menu: link lists and .url shortcuts open in ByteRush's New download dialog.
Name: "{usersendto}\{#AppName}"; Filename: "{app}\{#AppExe}"

[Run]
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent
; "Update now" in the app runs the installer silently with /LAUNCH=1: start the new version.
Filename: "{app}\{#AppExe}"; Flags: nowait; Check: LaunchAfterUpdate

[Code]
const
  AppMutex = 'ByteRush.DownloadManager';

{ Asks a running ByteRush to save its state and quit (it listens for this broadcast),
  then waits up to 10 seconds for it to exit. }
procedure QuitRunningApp();
var
  Tries: Integer;
begin
  if not CheckForMutexes(AppMutex) then
    Exit;
  PostBroadcastMessage(RegisterWindowMessage('ByteRush.Quit'), 0, 0);
  Tries := 0;
  while CheckForMutexes(AppMutex) and (Tries < 100) do
  begin
    Sleep(100);
    Tries := Tries + 1;
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  QuitRunningApp();
  Result := '';
end;

function InitializeUninstall(): Boolean;
begin
  QuitRunningApp();
  Result := True;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
  begin
    { Registered by the app at startup for notifications (src/notify.rs). }
    RegDeleteKeyIncludingSubkeys(HKCU, 'Software\Classes\AppUserModelId\{#AppUserModelId}');
    { "Start with Windows" entry and Task Manager's on/off record for it (src/autostart.rs). }
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'ByteRush');
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run', 'ByteRush');
    { Download list, settings and saved cookies live in %APPDATA%\ByteRush. }
    if DirExists(ExpandConstant('{userappdata}\ByteRush')) and not UninstallSilent() then
      if MsgBox(CustomMessage('RemoveData'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
        DelTree(ExpandConstant('{userappdata}\ByteRush'), True, True, True);
  end;
end;

function LaunchAfterUpdate: Boolean;
begin
  Result := WizardSilent and (ExpandConstant('{param:LAUNCH|0}') = '1');
end;
