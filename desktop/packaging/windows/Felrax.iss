#ifndef AppVersion
#define AppVersion "0.1.0"
#endif
#ifndef SourceDir
#define SourceDir "."
#endif
#ifndef OutputDir
#define OutputDir "."
#endif
#ifndef IconPath
#define IconPath "crates\felrax-core\assets\imgs\felrax.ico"
#endif

[Setup]
AppId={{6C9C31A8-4FC3-4F0A-A8B0-3D4D60A5A4E4}
AppName=Felrax
AppVersion={#AppVersion}
AppPublisher=Felrax
AppPublisherURL=https://felrax.app
DefaultDirName={autopf}\Felrax
DefaultGroupName=Felrax
OutputDir={#OutputDir}
OutputBaseFilename=felrax-{#AppVersion}-windows-x86_64-installer
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=admin
Compression=lzma
SolidCompression=yes
WizardStyle=modern
SetupIconFile={#IconPath}
UninstallDisplayIcon={app}\felrax.ico

[Files]
Source: "{#SourceDir}\felrax-desktop.exe"; DestDir: "{app}"; DestName: "felrax.exe"; Flags: ignoreversion
Source: "{#SourceDir}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\THIRD_PARTY_NOTICES.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\third_party_licenses\*"; DestDir: "{app}\third_party_licenses"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#IconPath}"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\Felrax"; Filename: "{app}\felrax.exe"; WorkingDir: "{app}"; IconFilename: "{app}\felrax.ico"; AppUserModelID: "Somepub.Felrax"
Name: "{autodesktop}\Felrax"; Filename: "{app}\felrax.exe"; WorkingDir: "{app}"; IconFilename: "{app}\felrax.ico"; AppUserModelID: "Somepub.Felrax"

[Run]
Filename: "{app}\felrax.exe"; WorkingDir: "{app}"; Description: "Launch Felrax"; Flags: nowait postinstall skipifsilent
