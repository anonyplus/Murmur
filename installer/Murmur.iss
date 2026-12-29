; Inno Setup 6 installer script for Murmur (WinGet-compatible silent install!).
; Build via: iscc /DAppVersion=0.1.0 /DBundleDir=..\dist\Murmur-Portable installer\Murmur.iss

#ifndef AppVersion
  #define AppVersion "0.2.1"
#endif
#ifndef BundleDir
  #define BundleDir "..\dist\Murmur-Portable"
#endif
#ifndef OutputName
  #define OutputName "Murmur-v" + AppVersion + "-windows-x64-setup"
#endif

[Setup]
AppId={{7E8B63F0-2D9B-4C48-B3F4-9D2B01F18E21}
AppName=Murmur
AppVersion={#AppVersion}
AppVerName=Murmur {#AppVersion}
AppPublisher=Murmur Contributors
AppPublisherURL=https://github.com/anonyplus/Murmur
AppSupportURL=https://github.com/anonyplus/Murmur/issues
AppUpdatesURL=https://github.com/anonyplus/Murmur/releases
DefaultDirName={autopf}\Murmur
DefaultGroupName=Murmur
DisableProgramGroupPage=yes
LicenseFile=..\LICENSE
OutputDir=..\dist
OutputBaseFilename={#OutputName}
Compression=lzma2/ultra64
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog commandline
WizardStyle=modern
UninstallDisplayIcon={app}\murmur.exe
CloseApplications=force
RestartApplications=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "autostart"; Description: "Launch Murmur minimized in the system tray at Windows sign-in"; GroupDescription: "Startup:"; Flags: unchecked

[Files]
Source: "{#BundleDir}\murmur.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BundleDir}\*.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Murmur"; Filename: "{app}\murmur.exe"
Name: "{autodesktop}\Murmur"; Filename: "{app}\murmur.exe"; Tasks: desktopicon
Name: "{userstartup}\Murmur"; Filename: "{app}\murmur.exe"; Parameters: "--tray"; Tasks: autostart

[Run]
Filename: "{app}\murmur.exe"; Description: "{cm:LaunchProgram,Murmur}"; Flags: nowait postinstall skipifsilent

[Code]
procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
  begin
    // Mark as installed so user Data/ lives safely in %LOCALAPPDATA%\Murmur\Data across upgrades!
    SaveStringToFile(ExpandConstant('{app}\.installed'), 'Installed via Murmur Setup' + #13#10, False);
  end;
end;
