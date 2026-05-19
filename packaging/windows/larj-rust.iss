#ifndef MyAppVersion
#define MyAppVersion "0.1.0"
#endif

[Setup]
AppId={{1F909D08-B1A2-4E27-9F1E-62AC9B264F7D}
AppName=Larj Rust
AppVersion={#MyAppVersion}
DefaultDirName={autopf}\Larj Rust
DefaultGroupName=Larj Rust
OutputDir=..\..\dist
OutputBaseFilename=larj-rust-{#MyAppVersion}-setup
Compression=lzma
SolidCompression=yes
PrivilegesRequired=lowest

[Files]
Source: "..\..\dist\windows-staging\larj-rust.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\dist\windows-staging\larj-trigger.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\dist\windows-staging\settings.default.toml"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\dist\windows-staging\everything\Everything.exe"; DestDir: "{app}\everything"; Flags: ignoreversion skipifsourcedoesntexist

[Icons]
Name: "{group}\Larj Rust"; Filename: "{app}\larj-rust.exe"
Name: "{group}\Larj Trigger"; Filename: "{app}\larj-trigger.exe"
Name: "{autodesktop}\Larj Rust"; Filename: "{app}\larj-rust.exe"; Tasks: desktopicon

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Additional shortcuts:"; Flags: unchecked

[Run]
Filename: "{app}\larj-trigger.exe"; Description: "Start Larj Trigger"; Flags: nowait postinstall skipifsilent
