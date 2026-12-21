; Mico the Micophone for Windows: one installer with Mico and the usbip-win2 driver package
; that attaches Mico Mic (see docs/adr/0003-windows-virtual-mic.md).
; Built by scripts/package-windows.ps1, which defines Version, Stage, Out, InstallArch and OutputStem.

#ifndef Version
  #error Version is not defined: build with scripts/package-windows.ps1
#endif

[Setup]
AppId={{6F0D5C1A-6C2E-4C1B-9E0B-4D1C0A5E1C0F}
AppName=Mico the Micophone
AppVersion={#Version}
AppPublisher=Mico the Micophone
AppPublisherURL=https://github.com/paoloose/mico-the-micophone
VersionInfoProductName=Mico the Micophone
VersionInfoCompany=Mico the Micophone
VersionInfoDescription=Mico the Micophone Setup
DefaultDirName={autopf}\Mico
DefaultGroupName=Mico
DisableProgramGroupPage=yes
; Program Files and the usbip-win2 driver need an administrator, once
PrivilegesRequired=admin
; The bundled driver and application must match the native OS architecture.
ArchitecturesAllowed={#InstallArch}
ArchitecturesInstallIn64BitMode={#InstallArch}
; Application capture requires the build 20348 process loopback API.
MinVersion=10.0.20348
LicenseFile={#Stage}\Mico\LICENSE
OutputDir={#Out}
OutputBaseFilename={#OutputStem}
SetupIconFile=mico.ico
UninstallDisplayIcon={app}\mico-gui.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
SetupMutex=Global\MicoSetup
CloseApplications=no
RestartApplications=no

[Tasks]
Name: "autostart"; Description: "Start Mico when I sign in"; GroupDescription: "Startup:"; Flags: unchecked
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Shortcuts:"; Flags: unchecked

[Files]
Source: "close-running.ps1"; Flags: dontcopy
Source: "{#Stage}\Mico\*.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\Mico\lilv-0.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\Mico\plugins\*"; DestDir: "{app}\plugins"; Flags: ignoreversion recursesubdirs
Source: "{#Stage}\Mico\LICENSE"; DestDir: "{app}"
Source: "{#Stage}\Mico\licenses\*"; DestDir: "{app}\licenses"
Source: "{#Stage}\Mico\SHA256SUMS"; DestDir: "{app}"
Source: "{#Stage}\usbip-setup.exe"; DestDir: "{tmp}"; Flags: deleteafterinstall

[Icons]
Name: "{group}\Mico the Micophone"; Filename: "{app}\mico-gui.exe"
Name: "{autodesktop}\Mico the Micophone"; Filename: "{app}\mico-gui.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "Mico"; Tasks: not autostart; Flags: deletevalue
; Optional sign-in opens the window so the user can see and stop the microphone.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Mico"; ValueData: """{app}\mico-gui.exe"""; Tasks: autostart; Flags: uninsdeletevalue

[Run]
; usbip-win2's own installer: Microsoft-signed drivers; it briefly restarts the USB 3 hubs
Filename: "{tmp}\usbip-setup.exe"; Parameters: "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART"; StatusMsg: "Installing the usbip-win2 driver for Mico Mic (USB devices restart briefly)..."; Check: not UsbipInstalled; Flags: waituntilterminated
Filename: "{app}\mico-gui.exe"; Check: RestartMico; Flags: nowait runasoriginaluser
Filename: "{app}\mico-gui.exe"; Description: "Open Mico"; Check: not RestartMico; Flags: postinstall nowait skipifsilent

[UninstallRun]
; the daemon detaches Mico Mic and puts back apps it moved when it stops
Filename: "{app}\mico.exe"; Parameters: "daemon stop"; Flags: runhidden waituntilterminated; RunOnceId: "StopMico"

[Code]
var
  WasRunning: Boolean;

function RestartMico: Boolean;
begin
  Result := WasRunning or (ExpandConstant('{param:MICORESTART|0}') = '1');
end;

function UsbipInstalled: Boolean;
begin
  Result := FileExists(ExpandConstant('{commonpf64}\USBip\usbip.exe'));
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
begin
  Result := '';
  if not FileExists(ExpandConstant('{app}\mico.exe')) then exit;
  ExtractTemporaryFile('close-running.ps1');
  if not Exec(ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe'),
    ExpandConstant('-NoProfile -NonInteractive -ExecutionPolicy Bypass -File "{tmp}\close-running.ps1"'),
    ExpandConstant('{app}'), SW_HIDE, ewWaitUntilTerminated, Code)
    or ((Code <> 0) and (Code <> 10)) then
  begin
    Result := 'Finish your call, save your recording and close Mico before upgrading.';
    exit;
  end;
  WasRunning := WasRunning or (Code = 10);
  { A managed backend normally exits after its last window. Only invoke the
    guarded command if one remains. Older headless builds must stop manually. }
  if not Exec(ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe'),
    ExpandConstant('-NoProfile -NonInteractive -ExecutionPolicy Bypass -File "{tmp}\close-running.ps1" -CheckBackend'),
    ExpandConstant('{app}'), SW_HIDE, ewWaitUntilTerminated, Code) then
  begin
    Result := 'Could not check the running Mico audio server.';
    exit;
  end;
  if Code = 0 then exit;
  if (Code <> 11) or not ExecAsOriginalUser(ExpandConstant('{app}\mico.exe'), 'daemon update-stop', '',
    SW_HIDE, ewWaitUntilTerminated, Code) or (Code <> 0) then
  begin
    Result := 'Could not stop Mico safely. Finish calls, save recordings and stop the audio server before retrying.';
    exit;
  end;
  if not Exec(ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe'),
    ExpandConstant('-NoProfile -NonInteractive -ExecutionPolicy Bypass -File "{tmp}\close-running.ps1" -CheckBackend'),
    ExpandConstant('{app}'), SW_HIDE, ewWaitUntilTerminated, Code) or (Code <> 0) then
    Result := 'The Mico audio server is still running. Close it before retrying.';
end;
