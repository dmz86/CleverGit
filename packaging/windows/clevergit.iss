; Inno Setup 6 recipe for CleverGit 2.2 (Windows x64)
; Note: No Windows Explorer shell extensions are registered by this installer.

#ifndef MyAppVersion
  #define MyAppVersion "2.2.0"
#endif

#ifndef StageDir
  #define StageDir "..\..\target\packaging\windows\stage"
#endif

#define MyAppName "CleverGit"
#define MyAppPublisher "CleverGit Contributors"
#define MyAppExeName "clevergit.exe"

[Setup]
AppId={{8E7B4F2C-5C3E-4A9E-9A4E-2B6D7C3E2200}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName=CleverGit 2.2 ({#MyAppVersion})
AppPublisher={#MyAppPublisher}
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
OutputBaseFilename=CleverGit-{#MyAppVersion}-Setup-x64
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
LicenseFile=..\..\LICENSE
SetupIconFile={#StageDir}\clevergit.ico
UninstallDisplayIcon={app}\{#MyAppExeName}

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#StageDir}\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"
Name: "{group}\{cm:UninstallProgram,{#MyAppName}}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent
