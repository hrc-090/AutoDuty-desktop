# Run with PowerShell 7 on a clean Windows runner. The smoke test is offline.
$ErrorActionPreference = 'Stop'
if (!('AutoDutySmoke' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class AutoDutySmoke {
    [DllImport("user32.dll")] public static extern bool ShowWindowAsync(IntPtr hwnd, int command);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
}
'@
}
$root = Join-Path ([IO.Path]::GetTempPath()) ([Guid]::NewGuid().ToString('N'))
$exe = (Resolve-Path 'release/AutoDuty.exe').Path
$oldAppData = $env:APPDATA
$app = $again = $null
$profileDir = Join-Path $root 'com.hrc090.autoduty'
New-Item -ItemType Directory -Path $profileDir | Out-Null
try {
    $env:APPDATA = $root
    $app = Start-Process $exe -ArgumentList '--software' -PassThru
    $deadline = (Get-Date).AddSeconds(35)
    do {
        Start-Sleep -Milliseconds 250
        $app.Refresh()
        if ($app.HasExited) { throw "Startup failed with exit code $($app.ExitCode)" }
        if ((Get-Date) -gt $deadline) { throw 'No native window appeared' }
    } until ($app.MainWindowTitle -eq 'AutoDuty' -and $app.Responding)
    foreach ($file in @('config.json', '值日表.xlsx', 'aliases.xlsx')) {
        if (!(Test-Path (Join-Path $profileDir $file))) { throw "Missing $file" }
    }
    $window = $app.MainWindowHandle
    if (![AutoDutySmoke]::ShowWindowAsync($window, 6)) { throw 'Could not request minimize' }
    $deadline = (Get-Date).AddSeconds(5)
    while (![AutoDutySmoke]::IsIconic($window)) {
        Start-Sleep -Milliseconds 100
        if ((Get-Date) -gt $deadline) { throw 'Original window did not minimize' }
    }
    $again = Start-Process $exe -PassThru
    if (!$again.WaitForExit(8000) -or $again.ExitCode -ne 0 -or $app.HasExited) {
        throw 'Single-instance check failed'
    }
    $deadline = (Get-Date).AddSeconds(8)
    do {
        Start-Sleep -Milliseconds 150
        $app.Refresh()
        if ($app.HasExited -or (Get-Date) -gt $deadline) { throw 'Original window did not restore' }
    } until ($app.MainWindowTitle -eq 'AutoDuty' -and $app.Responding -and
             ![AutoDutySmoke]::IsIconic($app.MainWindowHandle))
    $foreground = [AutoDutySmoke]::GetForegroundWindow() -eq $app.MainWindowHandle
    Write-Host "Window, local profile and second launch restore passed. Foreground observed = $foreground"
} finally {
    $env:APPDATA = $oldAppData
    foreach ($p in @($again, $app)) {
        if ($p -and !$p.HasExited) { $p.Kill(); $p.WaitForExit() }
    }
    Remove-Item -Recurse -Force $root
}
