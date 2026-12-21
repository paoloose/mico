# Run by setup from the installed directory. Let Mico's own close dialog
# protect live calls and unsaved takes, and never close a development build.
param([switch]$CheckBackend)
$ErrorActionPreference = 'Stop'
if ($CheckBackend) {
    $backend = Join-Path (Get-Location) 'micod-wasapi.exe'
    foreach ($process in @(Get-Process -Name micod-wasapi -ErrorAction SilentlyContinue)) {
        if (!$process.HasExited -and (!$process.Path -or $process.Path -eq $backend) -and !$process.WaitForExit(5000)) {
            exit 11
        }
    }
    exit 0
}
$exe = Join-Path (Get-Location) 'mico-gui.exe'
$windows = @(Get-Process -Name mico-gui -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -eq $exe })
if (!$windows.Count) { exit 0 }
foreach ($window in $windows) {
    if (!$window.HasExited -and (!$window.CloseMainWindow() -or !$window.WaitForExit(30000))) {
        exit 1
    }
}
exit 10
