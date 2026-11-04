#ifndef AppVersion
#define AppVersion "0.1.0"
#endif
#ifndef SourceDir
#define SourceDir "."
#endif
#ifndef OutputDir
#define OutputDir "."
#endif

[Setup]
AppId={{6C9C31A8-4FC3-4F0A-A8B0-3D4D60A5A4E4}
AppName=Felrax
AppVersion={#AppVersion}
AppPublisher=MallorKingsepp
AppPublisherURL=https://github.com/Somepub/felrax
DefaultDirName={autopf}\Felrax
DefaultGroupName=Felrax
OutputDir={#OutputDir}
OutputBaseFilename=felrax-{#AppVersion}-windows-x86_64-installer
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=admin
Compression=lzma
SolidCompression=yes
WizardStyle=modern
UninstallDisplayIcon={app}\felrax.exe

[Files]
Source: "{#SourceDir}\felrax-desktop.exe"; DestDir: "{app}"; DestName: "felrax.exe"; Flags: ignoreversion

[Icons]
Name: "{group}\Felrax"; Filename: "{app}\felrax.exe"
Name: "{autodesktop}\Felrax"; Filename: "{app}\felrax.exe"

[Run]
Filename: "{app}\felrax.exe"; Description: "Launch Felrax"; Flags: nowait postinstall skipifsilent
