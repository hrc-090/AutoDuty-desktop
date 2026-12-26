# Inspect only the app windows on a disposable runner. WebView2 in release mode
# may expose accessibility controls without exposing a debugging port.
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$AppProcessId = [int]$env:AUTODUTY_TEST_PID
$Process = Get-Process -Id $AppProcessId
Write-Output "Main window [$($Process.MainWindowTitle)] Responding=$($Process.Responding)"
$Browser = Get-CimInstance Win32_Process -Filter "ParentProcessId = $AppProcessId AND Name = 'msedgewebview2.exe'"
Write-Output "WebView2 child processes: $(@($Browser).Count)"
$Condition = [System.Windows.Automation.PropertyCondition]::new(
  [System.Windows.Automation.AutomationElement]::ProcessIdProperty, $AppProcessId
)
$Root = [System.Windows.Automation.AutomationElement]::RootElement
$Windows = $Root.FindAll([System.Windows.Automation.TreeScope]::Children, $Condition)
foreach ($Window in $Windows) {
    Write-Output "Window [$($Window.Current.Name)] class=$($Window.Current.ClassName)"
    $Controls = $Window.FindAll([System.Windows.Automation.TreeScope]::Descendants,
        [System.Windows.Automation.Condition]::TrueCondition)
    foreach ($Control in $Controls) {
        if ($Control.Current.Name) {
            Write-Output "$($Control.Current.ControlType.ProgrammaticName) [$($Control.Current.Name)]"
        }
    }
}
