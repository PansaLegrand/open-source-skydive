[Setup]
AppId=io.github.pansalegrand.opensourceskydive
AppName=Open Source Skydive
AppVersion={#Version}
DefaultDirName={localappdata}\Programs\Skydive
PrivilegesRequired=lowest
OutputBaseFilename=Skydive-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
[Files]
Source: "{#Release}\open-source-skydive.exe"; DestDir: "{app}"
Source: "..\..\docs\whisper-license.txt"; DestDir: "{app}"
[Icons]
Name: "{userprograms}\Open Source Skydive"; Filename: "{app}\open-source-skydive.exe"
