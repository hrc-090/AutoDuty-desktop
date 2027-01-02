# Run with PowerShell 7 on a clean Windows runner. The smoke test is offline.
$ErrorActionPreference = 'Stop'
function Invoke-AutoDutyInstallerRaw {
    param(
        [Parameter(Mandatory)][string]$InstallerPath,
        [Parameter(Mandatory)][string]$InstallerArguments
    )
    $startInfo = [System.Diagnostics.ProcessStartInfo]::new()
    $startInfo.FileName = $InstallerPath
    $startInfo.Arguments = $InstallerArguments
    $startInfo.UseShellExecute = $false
    $process = [System.Diagnostics.Process]::Start($startInfo)
    $process.WaitForExit()
    return $process
}
if (!('AutoDutySmoke' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class AutoDutySmoke {
    [StructLayout(LayoutKind.Sequential)]
    private struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] private static extern bool GetWindowRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll")] private static extern bool GetClientRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll")] private static extern uint GetDpiForWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool IsZoomed(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    private static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string name, string title);
    [DllImport("user32.dll")]
    private static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint processId);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    private static extern bool PostMessage(IntPtr hwnd, uint msg, IntPtr wParam, IntPtr lParam);

    private static IntPtr FindOwnedWindow(int processId, string name, string title, bool visibleOnly) {
        IntPtr hwnd = IntPtr.Zero;
        while ((hwnd = FindWindowEx(IntPtr.Zero, hwnd, name, title)) != IntPtr.Zero) {
            GetWindowThreadProcessId(hwnd, out uint owner);
            if (owner == processId && (!visibleOnly || IsWindowVisible(hwnd))) return hwnd;
        }
        return IntPtr.Zero;
    }
    public static bool HasVisibleMainWindow(int processId) {
        return FindOwnedWindow(processId, null, "AutoDuty", true) != IntPtr.Zero;
    }
    public static bool HasCustomCaption(IntPtr hwnd) {
        return GetClientRect(hwnd, out Rect client) && GetWindowRect(hwnd, out Rect frame)
            && client.Right == frame.Right - frame.Left && client.Bottom == frame.Bottom - frame.Top;
    }
    public static bool ClickCaption(IntPtr hwnd, int fromRight) {
        // Send pointer events through the Slint hit test. Direct SW_* requests
        // would not exercise the custom caption or its button bindings.
        if (!GetClientRect(hwnd, out Rect client)) return false;
        double scale = GetDpiForWindow(hwnd) / 96.0;
        int x = client.Right - (int)Math.Round(fromRight * scale);
        int y = (int)Math.Round(18 * scale);
        IntPtr point = (IntPtr)((y << 16) | x);
        return x > 0 && y > 0 && PostMessage(hwnd, 0x0200, IntPtr.Zero, point)
            && PostMessage(hwnd, 0x0201, (IntPtr)1, point)
            && PostMessage(hwnd, 0x0202, IntPtr.Zero, point);
    }
    public static bool ExitFromTray(int processId) {
        IntPtr hwnd = FindOwnedWindow(processId, "AutoDuty.Native.Tray", null, false);
        // The same WM_COMMAND and menu ID that TrackPopupMenu posts on Exit.
        return hwnd != IntPtr.Zero && PostMessage(hwnd, 0x0111, (IntPtr)3, IntPtr.Zero);
    }
}
'@
}
function Test-AutoDutyTrayExit {
    param([Parameter(Mandatory)][System.Diagnostics.Process]$Application)
    $timer = [Diagnostics.Stopwatch]::StartNew()
    if (![AutoDutySmoke]::ExitFromTray($Application.Id)) {
        throw "No tray command receiver for PID $($Application.Id)"
    }
    if (!$Application.WaitForExit(3500) -or $Application.ExitCode -ne 0) {
        throw "Tray exit failed for PID $($Application.Id)"
    }
    $lock = [IO.File]::Open((Join-Path $profileDir 'native.lock'), 'Open', 'ReadWrite', 'None')
    $lock.Dispose()
    Write-Host "Tray exit and profile lock release passed in $($timer.ElapsedMilliseconds) ms."
}

$root = Join-Path ([IO.Path]::GetTempPath()) ([Guid]::NewGuid().ToString('N'))
$exe = (Resolve-Path 'release/AutoDuty.exe').Path
$installer = (Resolve-Path 'release/AutoDuty-Setup-x64.exe').Path
$oldAppData = $env:APPDATA
$oldProcessTrace = $env:AUTODUTY_INSTALLER_TRACE_PID
$oldPathTrace = $env:AUTODUTY_INSTALLER_TRACE_PATH
$app = $again = $installCheck = $installed = $null
$profileDir = Join-Path $root 'com.hrc090.autoduty'
New-Item -ItemType Directory -Path $profileDir | Out-Null
try {
    $env:APPDATA = $root
    $env:AUTODUTY_INSTALLER_TRACE_PID = '1'
    $env:AUTODUTY_INSTALLER_TRACE_PATH = Join-Path $root 'installer-trace.txt'
    Write-Host "Installer trace path = $env:AUTODUTY_INSTALLER_TRACE_PATH"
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
    if (![AutoDutySmoke]::HasCustomCaption($window)) { throw 'Found native non-client title bar' }
    foreach ($maximize in @($true, $false)) {
        if (![AutoDutySmoke]::ClickCaption($window, 69)) { throw 'Could not click maximize/restore' }
        $deadline = (Get-Date).AddSeconds(5)
        do {
            Start-Sleep -Milliseconds 100
            if ((Get-Date) -gt $deadline) { throw "Custom caption failed to set maximized=$maximize" }
        } until ([AutoDutySmoke]::IsZoomed($window) -eq $maximize)
    }
    if (![AutoDutySmoke]::ClickCaption($window, 115)) { throw 'Could not click minimize' }
    $deadline = (Get-Date).AddSeconds(5)
    while (![AutoDutySmoke]::IsIconic($window)) {
        Start-Sleep -Milliseconds 100
        if ((Get-Date) -gt $deadline) { throw 'Original window did not minimize' }
    }
    Write-Host 'Frameless window, custom maximize, restore and minimize passed.'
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

    $installDir = Join-Path $root 'Custom AutoDuty Install'
    $installArguments = '/S /D=' + $installDir
    $installCheck = Invoke-AutoDutyInstallerRaw -InstallerPath $installer -InstallerArguments $installArguments
    if ($installCheck.ExitCode -ne (1000000 + $app.Id) -or (Test-Path (Join-Path $installDir 'AutoDuty.exe'))) {
        throw "The installer did not report a running AutoDuty process (exit code $($installCheck.ExitCode))"
    }
    Write-Host "Installer correctly stopped before replacing running AutoDuty PID $($app.Id)."

    Test-AutoDutyTrayExit $app
    $app = $null

    $unregisteredDir = Join-Path $root 'Existing AutoDuty Copy'
    New-Item -ItemType Directory -Path $unregisteredDir | Out-Null
    $unregisteredExe = Join-Path $unregisteredDir 'AutoDuty.exe'
    Set-Content -NoNewline -Path $unregisteredExe -Value 'preserve-unregistered-install'
    $installCheck = Invoke-AutoDutyInstallerRaw -InstallerPath $installer -InstallerArguments ('/S /D=' + $unregisteredDir)
    if ($installCheck.ExitCode -ne 3 -or !(Test-Path $unregisteredExe) -or
        (Get-Content -Raw $unregisteredExe) -ne 'preserve-unregistered-install') {
        throw "Unregistered-target confirmation did not block silent install (exit code $($installCheck.ExitCode))"
    }
    Write-Host 'Silent installation correctly preserved an unregistered target.'

    $installCode = 1000001
    for ($attempt = 1; $attempt -le 6 -and ($installCode -eq 2 -or $installCode -gt 1000000); $attempt++) {
        $remaining = @(Get-Process -Name AutoDuty -ErrorAction SilentlyContinue)
        Write-Host "Custom-install attempt $attempt starts with $($remaining.Count) AutoDuty process(es)."
        if ($remaining.Count -gt 0) {
            $processDetails = ($remaining | ForEach-Object { '{0} session={1} path={2}' -f $_.Id, $_.SessionId, $_.Path }) -join '; '
            Write-Host "Remaining AutoDuty processes: $processDetails"
        }
        $installCheck = Invoke-AutoDutyInstallerRaw -InstallerPath $installer -InstallerArguments $installArguments
        $installCode = $installCheck.ExitCode
        if ($installCode -gt 1000000) {
            $matchedPid = $installCode - 1000000
            $matchedProcess = Get-Process -Id $matchedPid -ErrorAction SilentlyContinue
            Write-Host "Installer matched PID $matchedPid. PowerShell found it after the check: $([bool]$matchedProcess)."
            if ($matchedProcess) {
                Write-Host "Matched process session=$($matchedProcess.SessionId), path=$($matchedProcess.Path)."
            }
        } elseif ($installCode -eq 2) {
            $remaining = @(Get-Process -Name AutoDuty -ErrorAction SilentlyContinue)
            Write-Host "Installer reported a running process. Immediate process query returned $($remaining.Count)."
            if ($remaining.Count -gt 0) {
                $processDetails = ($remaining | ForEach-Object { '{0} session={1} path={2}' -f $_.Id, $_.SessionId, $_.Path }) -join '; '
                Write-Host "Remaining AutoDuty processes: $processDetails"
            }
            if ($attempt -lt 6) { Start-Sleep -Milliseconds 500 }
        }
    }
    if ($installCode -ne 0) {
        $targetState = if (Test-Path $installDir -PathType Container) {
            $entries = @(Get-ChildItem -Force -Path $installDir | ForEach-Object Name)
            if ($entries.Count) { $entries -join ', ' } else { '<empty directory>' }
        } else { '<directory missing>' }
        Write-Host "Custom install target after failure: $installDir ($targetState)."
        if (Test-Path $env:AUTODUTY_INSTALLER_TRACE_PATH) {
            Get-Content -Path $env:AUTODUTY_INSTALLER_TRACE_PATH | ForEach-Object { Write-Host "Installer trace: $_" }
        }
        throw "Custom-directory install failed with exit code $installCode after retrying once the old process had exited"
    }
    $installedExe = Join-Path $installDir 'AutoDuty.exe'
    if (!(Test-Path $installedExe)) { throw 'Custom installation directory was not used' }
    $installed = Start-Process $installedExe -ArgumentList '--software' -PassThru
    $deadline = (Get-Date).AddSeconds(35)
    do {
        Start-Sleep -Milliseconds 250
        $installed.Refresh()
        if ($installed.HasExited) { throw "Custom install startup failed with exit code $($installed.ExitCode)" }
        if ((Get-Date) -gt $deadline) { throw 'Installed application window did not appear' }
    } until ($installed.MainWindowTitle -eq 'AutoDuty' -and $installed.Responding)
    Write-Host 'Custom-directory installation and installed launch passed.'
    # Process.MainWindowHandle can still refer to a cached HWND or a helper
    # window. Check the actual window and any replacement created by winit.
    $installedWindow = $installed.MainWindowHandle
    if (![AutoDutySmoke]::HasVisibleMainWindow($installed.Id)) { throw 'No visible AutoDuty window before close' }
    if (![AutoDutySmoke]::ClickCaption($installedWindow, 23)) { throw 'Could not click custom close' }
    $deadline = (Get-Date).AddSeconds(5)
    do {
        Start-Sleep -Milliseconds 80
        $installed.Refresh()
        if ($installed.HasExited) { throw 'Closing the window unexpectedly exited the app' }
        if ((Get-Date) -gt $deadline) {
            $positionSaved = Test-Path (Join-Path $profileDir 'window.json')
            throw "Installed window did not hide to tray. Original HWND $installedWindow, current HWND $($installed.MainWindowHandle), saved position $positionSaved"
        }
    } until (![AutoDutySmoke]::IsWindowVisible($installedWindow) -and
             ![AutoDutySmoke]::HasVisibleMainWindow($installed.Id))
    Write-Host "Close to tray passed. Original HWND $installedWindow, process main HWND $($installed.MainWindowHandle)."
    Test-AutoDutyTrayExit $installed
    if (Test-Path (Join-Path $profileDir 'history.json')) { throw 'Exit unexpectedly sent a notification' }
} finally {
    $env:APPDATA = $oldAppData
    $env:AUTODUTY_INSTALLER_TRACE_PID = $oldProcessTrace
    $env:AUTODUTY_INSTALLER_TRACE_PATH = $oldPathTrace
    foreach ($p in @($again, $app, $installCheck, $installed)) {
        if ($p -and !$p.HasExited) { $p.Kill(); $p.WaitForExit() }
    }
    Remove-Item -Recurse -Force $root
}
