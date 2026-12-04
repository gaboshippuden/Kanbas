; Kanbas Windows installer (Inno Setup 6).
;
; Build the app with the C runtime linked in, so it runs on any Windows 10/11 without the
; Visual C++ Redistributable, then compile this script:
;
;   set RUSTFLAGS=-C target-feature=+crt-static
;   cargo build --release -p kanbas --target-dir target/dist
;   ISCC.exe apps\kanbas\packaging\kanbas.iss
;
; The installer lands in target\installer. It installs for the current user (no administrator
; rights): the app in %LOCALAPPDATA%\Programs\Kanbas, Start menu and optional desktop shortcuts,
; and an uninstaller. Boards and canvases live in %APPDATA%\Kanbas and are kept on uninstall.
; kanbas-mcp.exe (the MCP server for AI assistants) is installed next to the app. Register it with
;   claude mcp add --scope user kanbas -- "%LOCALAPPDATA%\Programs\Kanbas\kanbas-mcp.exe"

#define AppName "Kanbas"
#define AppVersion "0.4.0"
#define AppExe "kanbas.exe"
#define Root "..\..\.."

[Setup]
AppId={{6C2B9A54-3E1F-4D8B-9A7C-5B1E2F0D4A91}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=gaboshippuden
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir={#Root}\target\installer
OutputBaseFilename=Kanbas-Setup-{#AppVersion}
SetupIconFile=..\assets\icon\kanbas.ico
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName}
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes

[Languages]
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "{#Root}\target\dist\release\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\target\dist\release\kanbas-mcp.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent
