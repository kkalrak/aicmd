param([string]$Exe = "$PSScriptRoot\dist\aicmd.exe")
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\Test-Window.ps1"
$previous = $env:AICMD_PROBE
$env:AICMD_PROBE = Join-Path $env:TEMP ("aicmd-pi-" + [guid]::NewGuid() + ".txt")
try {
    foreach ($mode in 'ctrl-c','ctrl-c-after-click','ctrl-d') {
        $app = Start-Process -FilePath $Exe -ArgumentList pi -WindowStyle Hidden -PassThru
        $window = [IntPtr]::Zero
        try {
            $window = Wait-LauncherCondition {
                $h = [LauncherProbe]::Find($app.Id)
                if ($h -ne [IntPtr]::Zero -and [LauncherProbe]::Panes($h).Length -eq 2) { $h }
            } 'Missing panes'
            $right = [LauncherProbe]::Panes($window)[1]
            Start-Sleep -Seconds 2
            [LauncherProbe]::TypeLine($right,'')
            $piProcess = Wait-LauncherCondition {
                $hosts = Get-CimInstance Win32_Process -Filter "ParentProcessId=$($app.Id)" | Where-Object Name -Match '^(powershell|pwsh)\.exe$'
                foreach ($ps in $hosts) {
                    Get-CimInstance Win32_Process -Filter "ParentProcessId=$($ps.ProcessId) AND Name='node.exe'" | Where-Object CommandLine -Match 'pi-coding-agent'
                }
            } 'Pi did not start'
            $node = Get-Process -Id $piProcess.ProcessId
            $null = Wait-LauncherCondition {
                Get-CimInstance Win32_Process -Filter "ParentProcessId=$($node.Id) AND Name='aicmd.exe'"
            } 'Pi MCP server did not start'
            Start-Sleep -Seconds 2
            if ($mode -eq 'ctrl-d') {
                [void][LauncherProbe]::PostMessage($right,258,4,0)
            } else {
                if ($mode -eq 'ctrl-c-after-click') {
                    # Minor pointer movement over an empty cell must not swallow Ctrl+C.
                    $xy = 10 + (12 * 19 + 7) * 65536
                    [void][LauncherProbe]::PostMessage($right,0x201,1,$xy)
                    [void][LauncherProbe]::PostMessage($right,0x200,1,($xy+1))
                    [void][LauncherProbe]::PostMessage($right,0x202,0,($xy+1))
                }
                [void][LauncherProbe]::PostMessage($right,258,3,0)
                Start-Sleep -Milliseconds 200
                [void][LauncherProbe]::PostMessage($right,258,3,0)
            }
            if (!$node.WaitForExit(8000)) { throw "$mode Pi still running" }
            Start-Sleep -Milliseconds 700
            [LauncherProbe]::TypeLine($right,'$PID | Set-Content -LiteralPath $env:AICMD_PROBE')
            $result = Wait-LauncherCondition {
                Get-Content -LiteralPath $env:AICMD_PROBE -ErrorAction SilentlyContinue
            } "$mode PowerShell did not respond"
            if ($result -ne $piProcess.ParentProcessId) { throw "$mode PowerShell did not respond" }
            "$mode returned to PowerShell PID $result"
            Remove-Item -LiteralPath $env:AICMD_PROBE
        } finally {
            if ($window -ne [IntPtr]::Zero) { [void][LauncherProbe]::PostMessage($window,16,0,0) }
            if (!$app.WaitForExit(3000)) { $app.Kill() }
        }
    }
} finally {
    Remove-Item -LiteralPath $env:AICMD_PROBE -ErrorAction SilentlyContinue
    $env:AICMD_PROBE = $previous
}
