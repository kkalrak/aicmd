param([string]$Exe = "$PSScriptRoot\dist\aicmd.exe")
$ErrorActionPreference="Stop"
. "$PSScriptRoot\Test-Window.ps1"
function Read-LeftState([string]$prefix){
    if(Test-Path -LiteralPath $file){Remove-Item -LiteralPath $file}
    [LauncherProbe]::TypeLine($left,($prefix + ' "$PID/$aiProbe" | Set-Content -LiteralPath $env:AICMD_PROBE'))
    Wait-LauncherCondition {if(Test-Path -LiteralPath $file){Get-Content -LiteralPath $file -ErrorAction SilentlyContinue}} 'No response from left PowerShell'
}
function Get-RunningAgent([string]$pattern){
    $hosts=@(Get-CimInstance Win32_Process -Filter "ParentProcessId=$($process.Id)" | Where-Object Name -Match '^(powershell|pwsh)\.exe$')
    if($hosts.Count -ne 2){return}
    Get-CimInstance Win32_Process -Filter ('ParentProcessId='+($hosts.ProcessId -join ' OR ParentProcessId=')) | Where-Object Name -Match $pattern | Select-Object -First 1
}
$file=Join-Path $env:TEMP ("aicmd-probe-"+[guid]::NewGuid()+".txt")
$previous=$env:AICMD_PROBE
$env:AICMD_PROBE=$file
try {
    foreach($kind in 'codex','claude'){
        $process=Start-Process -FilePath $Exe -ArgumentList $kind -WindowStyle Hidden -PassThru
        $window=[IntPtr]::Zero
        try {
            $window=Wait-LauncherCondition { $h=[LauncherProbe]::Find($process.Id); if($h -ne [IntPtr]::Zero -and [LauncherProbe]::Panes($h).Length -eq 2){$h} } 'Missing panes'
            $left=[LauncherProbe]::Panes($window)[0]
            $right=[LauncherProbe]::Panes($window)[1]
            Start-Sleep -Seconds 2
            $state=Read-LeftState '$aiProbe=731;'
            if($state -notmatch '^\d+/731$'){throw "Unexpected state $state"}
            if(Get-RunningAgent '^(codex|claude)'){throw 'Agent started on app launch'}
            "$kind startup: no agent"
            if($kind -eq 'claude'){
                foreach($button in 0,0,1){
                    [LauncherProbe]::Click($window,$button)
                    Start-Sleep -Milliseconds 500
                    $panes=[LauncherProbe]::Panes($window)
                    if($panes.Length -ne 2 -or $panes[0] -ne $left -or $panes[1] -ne $right){throw 'Click replaced a pane'}
                    if(Get-RunningAgent '^(codex|claude)'){throw 'Click started an agent'}
                    "Button $button : no agent, same two panes"
                }
            }
            [LauncherProbe]::TypeLine($right,'')
            $agent=Wait-LauncherCondition { Get-RunningAgent "^$kind.*\.exe$" } "$kind did not start on Enter"
            if($agent.CommandLine -notmatch 'dangerously-'){throw 'Missing YOLO'}
            $server=Wait-LauncherCondition {
                Get-CimInstance Win32_Process -Filter "ParentProcessId=$($agent.ProcessId) AND Name='aicmd.exe'" |
                    Where-Object CommandLine -Match '--mcp' | Select-Object -First 1
            } "$kind MCP did not start"
            $after=Read-LeftState ''
            if($state -ne $after){throw "Lost left shell $after"}
            "Enter: $kind PID $($agent.ProcessId), left PID/variable=$after, MCP=$($server.ProcessId)"
        } finally {
            if($window -ne [IntPtr]::Zero){[void][LauncherProbe]::PostMessage($window,16,0,0)}
            if(!$process.WaitForExit(2500)){$process.Kill()}
        }
    }
} finally {
    $env:AICMD_PROBE=$previous
    if(Test-Path -LiteralPath $file){Remove-Item -LiteralPath $file}
}