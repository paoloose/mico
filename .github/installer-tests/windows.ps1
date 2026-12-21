# Drive the production PowerShell monitor with a disposable setup process.
# The notification is a real WinForms dialog in the runner's desktop.
$ErrorActionPreference = 'Stop'
$monitor = (Resolve-Path 'crates/mico-gui/src/updates/windows.ps1').Path
$fixture = Join-Path $env:RUNNER_TEMP 'installer-fixture.exe'
Add-Type -OutputAssembly $fixture -OutputType WindowsApplication -TypeDefinition @'
using System;
using System.IO;
using System.Threading;
class Setup {
    public static int Main(string[] args) {
        if (String.Join(" ", args) != "/SILENT /NORESTART /MICORESTART=1") return 99;
        Thread.Sleep(1200);
        File.WriteAllText(Environment.GetEnvironmentVariable("RESULT_FILE"), "finished");
        return Int32.Parse(Environment.GetEnvironmentVariable("SETUP_RESULT"));
    }
}
'@
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public class Dialog {
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    public static extern IntPtr FindWindow(string cls, string title);
    [DllImport("user32.dll")]
    public static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    public static extern uint GetDlgItemText(IntPtr window, int id, StringBuilder text, int count);
    [DllImport("user32.dll")]
    public static extern bool PostMessage(IntPtr window, uint message, IntPtr w, IntPtr l);
}
'@
foreach ($code in 0, 2, 5) {
    $env:MICO_SETUP_DIR = Join-Path $env:RUNNER_TEMP "Mico test $code"
    New-Item -ItemType Directory $env:MICO_SETUP_DIR | Out-Null
    $env:MICO_SETUP = Join-Path $env:MICO_SETUP_DIR 'setup.exe'
    Copy-Item $fixture $env:MICO_SETUP
    $env:SETUP_RESULT = "$code"
    $env:RESULT_FILE = Join-Path $env:RUNNER_TEMP "finished-$code"
    $p = Start-Process powershell.exe -PassThru -WindowStyle Hidden -ArgumentList @(
        '-NoProfile','-NonInteractive','-ExecutionPolicy','Bypass','-File',"`"$monitor`"")
    $deadline = (Get-Date).AddSeconds(30)
    $message = ''
    while (!$p.WaitForExit(100) -and (Get-Date) -lt $deadline) {
        $window = [Dialog]::FindWindow('#32770','Mico update')
        if ($window -eq [IntPtr]::Zero) { continue }
        [uint32]$owner = 0
        [void][Dialog]::GetWindowThreadProcessId($window, [ref]$owner)
        if ($owner -ne $p.Id) { continue }
        $text = New-Object System.Text.StringBuilder 1024
        [void][Dialog]::GetDlgItemText($window, 65535, $text, 1024)
        $message = $text.ToString()
        Write-Host "Observed Mico update dialog for setup result $code"
        [void][Dialog]::PostMessage($window, 0x10, [IntPtr]::Zero, [IntPtr]::Zero)
        break
    }
    if (!$p.WaitForExit(5000)) { $p.Kill(); throw 'Monitor did not finish' }
    if (!(Test-Path $env:RESULT_FILE) -or (Test-Path $env:MICO_SETUP_DIR)) { throw 'Bad monitor lifetime or cleanup' }
    if ($code -eq 0) {
        if ($p.ExitCode -ne 0 -or $message) { throw 'Successful installer reported failure' }
    } elseif ($p.ExitCode -ne 1 -or $message -notlike "*exit $code*") {
        throw "Missing failure notification for exit $code. Got '$message'"
    }
    Write-Host "Monitor completed after fixture exit $code and cleaned up"
}
