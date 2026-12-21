# Setup can close the calling GUI. Keep reporting and cleanup in this process.
$ErrorActionPreference = 'Stop'
$result = 1
try {
    $setup = Start-Process -FilePath $env:MICO_SETUP -ArgumentList '/SILENT','/NORESTART','/MICORESTART=1' -PassThru
    # -Wait also waits for descendants, including the newly launched GUI.
    $setup.WaitForExit()
    $result = $setup.ExitCode
    if ($result -ne 0) {
        throw "Setup was cancelled or failed (exit $result)."
    }
} catch {
    $result = 1
    Add-Type -AssemblyName System.Windows.Forms
    [void][System.Windows.Forms.MessageBox]::Show("Mico could not finish updating. $($_.Exception.Message) Reopen Mico and try again.", 'Mico update')
} finally {
    Remove-Item -LiteralPath $env:MICO_SETUP -ErrorAction SilentlyContinue
    [IO.Directory]::Delete((Split-Path $env:MICO_SETUP))
}
exit $result
