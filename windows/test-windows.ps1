# Run from an interactive Windows desktop with the published executable.
param([string]$Exe = "$PSScriptRoot\LidRelay.Local.exe")
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
$p = Start-Process -FilePath $Exe -PassThru
try {
    for ($i=0; $i -lt 120; $i++){
        $p.Refresh()
        if($p.HasExited){throw "Unexpected exit $($p.ExitCode)"}
        if($p.MainWindowHandle -ne 0){break}
        Start-Sleep -Milliseconds 500
    }
    if ($p.MainWindowTitle -ne "LidRelay Local"){throw "Main window missing"}
    $root=[System.Windows.Automation.AutomationElement]::FromHandle($p.MainWindowHandle)
    foreach($id in @("History","Refresh","Prefs","Input","Send","Attach")){
        $filter=New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::AutomationIdProperty,$id)
        $item=$root.FindFirst([System.Windows.Automation.TreeScope]::Descendants,$filter)
        if(!$item -or $item.Current.IsOffscreen){throw "Missing or hidden: $id"}
    }
    Write-Output "PASS LidRelay Local desktop"
} finally {
    if(!$p.HasExited){[void]$p.CloseMainWindow()}
}
