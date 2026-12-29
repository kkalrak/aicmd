param([string]$Exe = "$PSScriptRoot\dist\aicmd.exe")
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\Test-Window.ps1"
$Exe = (Resolve-Path -LiteralPath $Exe).Path
$root = Join-Path $PSScriptRoot "target\startup-$([guid]::NewGuid())"
foreach ($case in 'corrupt','no-temp','windows-powershell') {
    $dir = Join-Path $root $case
    $state = Join-Path $dir 'AiCmd\session.json'
    New-Item -ItemType Directory -Path (Split-Path $state) -Force | Out-Null
    $info = [Diagnostics.ProcessStartInfo]::new($Exe)
    $info.UseShellExecute = $false
    $info.WindowStyle = 'Hidden'
    $info.EnvironmentVariables['LOCALAPPDATA'] = $dir
    $info.EnvironmentVariables['AICMD_PROBE'] = "$dir\result"
    if ($case -eq 'corrupt') { [IO.File]::WriteAllText($state,'{broken') }
    if ($case -eq 'no-temp') {
        [IO.File]::WriteAllText("$dir\blocked",'file')
        $info.EnvironmentVariables['TEMP'] = "$dir\blocked"
        $info.EnvironmentVariables['TMP'] = "$dir\blocked"
    }
    if ($case -eq 'windows-powershell') {
        $info.EnvironmentVariables['PATH'] = "$env:SystemRoot\System32\WindowsPowerShell\v1.0;$env:SystemRoot\System32;$env:SystemRoot"
    }
    $window = [IntPtr]::Zero
    $app = [Diagnostics.Process]::Start($info)
    try {
        $window = Wait-LauncherCondition {
            if ($app.HasExited) { throw "$case exited early" }
            $h = [LauncherProbe]::Find($app.Id)
            if ($h -ne [IntPtr]::Zero -and [LauncherProbe]::Panes($h).Length -eq 2) { $h }
        } "$case failed to open panes"
        foreach ($dll in 'vcruntime140.dll','vcruntime140_1.dll') {
            $local = Join-Path (Split-Path $Exe) $dll
            if ($app.Modules.FileName -notcontains $local) { throw "Not loaded from $local" }
        }
        Start-Sleep -Seconds 3
        $n = 0
        foreach ($pane in [LauncherProbe]::Panes($window)) {
            $n++
            [LauncherProbe]::TypeLine($pane,('[IO.File]::WriteAllText($env:AICMD_PROBE,"{0}")' -f $n))
            $null = Wait-LauncherCondition {
                (Get-Content -LiteralPath "$dir\result" -Raw -ErrorAction SilentlyContinue) -eq "$n"
            } "$case pane $n did not execute"
        }
    } finally {
        if ($window -ne [IntPtr]::Zero) { [void][LauncherProbe]::PostMessage($window,16,0,0) }
        if (!$app.WaitForExit(4000)) { $app.Kill(); throw "$case did not close" }
    }
    if ($case -eq 'corrupt' -and [IO.File]::ReadAllText($state) -ne '{broken') { throw 'Session overwritten' }
    if ($case -eq 'no-temp' -and (Test-Path -LiteralPath $state)) { throw 'Basic mode saved session' }
    "$case PASS"
}
