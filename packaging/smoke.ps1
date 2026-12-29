# Run with PowerShell 7 on a clean Windows runner. The smoke test is offline.
$ErrorActionPreference = 'Stop'
$root = Join-Path ([IO.Path]::GetTempPath()) ([Guid]::NewGuid().ToString('N'))
$exe = (Resolve-Path 'release/AutoDuty.exe').Path
$env:APPDATA = $root
$profileDir = Join-Path $root 'com.hrc090.autoduty'
New-Item -ItemType Directory -Path $profileDir | Out-Null
try {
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
    $again = Start-Process $exe -PassThru
    if (!$again.WaitForExit(8000) -or $again.ExitCode -ne 0 -or $app.HasExited) {
        throw 'Single-instance check failed'
    }
    Write-Host 'Window, local profile and second launch passed.'
} finally {
    foreach ($p in @($again, $app)) {
        if ($p -and !$p.HasExited) { $p.Kill(); $p.WaitForExit() }
    }
    Remove-Item -Recurse -Force $root
}
