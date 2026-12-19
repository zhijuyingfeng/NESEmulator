; Inno Setup script for the NES Emulator Windows installer.
; Build with: ISCC.exe /DAppVersion=0.1.0 /DSourceDir=path\to\staging /DOutDir=dist assets\windows\nes-app.iss
; SourceDir must contain nes-app.exe, nes-app.ico and vcruntime140.dll.
#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif
#ifndef SourceDir
  #define SourceDir "..\..\target\release"
#endif
#ifndef OutDir
  #define OutDir "..\..\dist\windows"
#endif

[Setup]
AppId={{8E7F3B3C-4F0B-4B8E-9F8E-2D7B6F4A1C11}
AppName=NES Emulator
AppVersion={#AppVersion}
AppPublisher=NES Emulator contributors
AppPublisherURL=https://github.com/zhijuyingfeng/NESEmulator
AppSupportURL=https://github.com/zhijuyingfeng/NESEmulator
AppUpdatesURL=https://github.com/zhijuyingfeng/NESEmulator
DefaultDirName={autopf}\NES Emulator
DefaultGroupName=NES Emulator
DisableProgramGroupPage=yes
ChangesAssociations=yes
MinVersion=10.0
OutputDir={#OutDir}
OutputBaseFilename=NES-Emulator-{#AppVersion}-windows-x64-setup
SetupIconFile=..\icon\nes-app.ico
UninstallDisplayIcon={app}\nes-app.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Additional icons:"; Flags: unchecked
Name: "fileassoc"; Description: "Associate .nes files with NES Emulator"; GroupDescription: "File associations:"

[Files]
Source: "{#SourceDir}\nes-app.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\nes-app.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\vcruntime140.dll"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist

[Icons]
Name: "{group}\NES Emulator"; Filename: "{app}\nes-app.exe"
Name: "{autodesktop}\NES Emulator"; Filename: "{app}\nes-app.exe"; Tasks: desktopicon

[Registry]
; File association for .nes (per-user when installed without admin, machine-wide otherwise).
Root: HKA; Subkey: "Software\Classes\.nes"; ValueType: string; ValueName: ""; ValueData: "NESEmulator.nes"; Flags: uninsdeletevalue; Tasks: fileassoc
Root: HKA; Subkey: "Software\Classes\NESEmulator.nes"; ValueType: string; ValueName: ""; ValueData: "NES ROM"; Flags: uninsdeletekey; Tasks: fileassoc
Root: HKA; Subkey: "Software\Classes\NESEmulator.nes\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\nes-app.ico"; Tasks: fileassoc
Root: HKA; Subkey: "Software\Classes\NESEmulator.nes\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\nes-app.exe"" ""%1"""; Tasks: fileassoc
Root: HKA; Subkey: "Software\Classes\Applications\nes-app.exe"; ValueType: string; ValueName: ""; ValueData: "NES Emulator"; Flags: uninsdeletekey; Tasks: fileassoc
Root: HKA; Subkey: "Software\Classes\Applications\nes-app.exe\SupportedTypes"; ValueType: string; ValueName: ".nes"; ValueData: ""; Flags: uninsdeletekey; Tasks: fileassoc
Root: HKA; Subkey: "Software\Classes\Applications\nes-app.exe\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\nes-app.exe"" ""%1"""; Tasks: fileassoc
; Register the .nes extension with the application's supported types.
Root: HKA; Subkey: "Software\Classes\.nes\OpenWithProgids"; ValueType: string; ValueName: "NESEmulator.nes"; ValueData: ""; Flags: uninsdeletevalue; Tasks: fileassoc
Root: HKA; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "NES Emulator"; ValueData: "Software\NESEmulator\Capabilities"; Flags: uninsdeletevalue; Tasks: fileassoc
Root: HKA; Subkey: "Software\NESEmulator\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "NES Emulator"; Flags: uninsdeletekey; Tasks: fileassoc
Root: HKA; Subkey: "Software\NESEmulator\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Play NES ROMs (iNES and NES 2.0)"; Tasks: fileassoc
Root: HKA; Subkey: "Software\NESEmulator\Capabilities\FileAssociations"; ValueType: string; ValueName: ".nes"; ValueData: "NESEmulator.nes"; Tasks: fileassoc
