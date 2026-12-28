param([string]$Exe = "$PSScriptRoot\dist\aicmd.exe")
$ErrorActionPreference='Stop'
. "$PSScriptRoot\Test-Window.ps1"
$file=Join-Path $env:TEMP ("aicmd-bs-"+[guid]::NewGuid()+".txt")
$previous=$env:AICMD_PROBE
$env:AICMD_PROBE=$file
$window=[IntPtr]::Zero
try {
    $process=Start-Process -FilePath $Exe -ArgumentList powershell -WindowStyle Hidden -PassThru
    $window=Wait-LauncherCondition { $h=[LauncherProbe]::Find($process.Id); if($h -ne [IntPtr]::Zero -and [LauncherProbe]::Panes($h).Length -eq 2){$h} } 'Missing panes'
    Start-Sleep -Seconds 2
    $korean=-join ([char]0xd55c,[char]0xae00,[char]0xc785,[char]0xb825)
    foreach($pane in [LauncherProbe]::Panes($window)){
        # An IME commit must reach the shell before queued WM_CHAR and Enter.
        foreach($next in 0x102,0x286){
            [void][LauncherProbe]::PostMessage($pane,0x102,39,1)
            [void][LauncherProbe]::PostMessage($pane,0x286,0xd55c,1)
            [void][LauncherProbe]::PostMessage($pane,$next,0xae00,1)
            [LauncherProbe]::TypeLine($pane,"' | Set-Content -Encoding UTF8 -LiteralPath "+'$env:AICMD_PROBE')
            $result=Wait-LauncherCondition {if(Test-Path -LiteralPath $file){Get-Content -LiteralPath $file -Encoding UTF8 -ErrorAction SilentlyContinue}} 'No IME result'
            if($result -cne $korean.Substring(0,2)){throw "IME commit order failed: [$result]"}
            "Pane $pane IME commit followed by $next passed"
            Remove-Item -LiteralPath $file
        }
        foreach($sample in @('hello world',"test $korean")){
            foreach($ch in ("'"+$sample).ToCharArray()){
                [void][LauncherProbe]::PostMessage($pane,0x102,[int]$ch,0)
            }
            [void][LauncherProbe]::PostMessage($pane,0x100,8,0x000e0001)
            [void][LauncherProbe]::PostMessage($pane,0x101,8,0xc00e0001)
            [LauncherProbe]::TypeLine($pane,"' | Set-Content -Encoding UTF8 -LiteralPath "+'$env:AICMD_PROBE')
            $result=Wait-LauncherCondition {if(Test-Path -LiteralPath $file){Get-Content -LiteralPath $file -Encoding UTF8 -ErrorAction SilentlyContinue}} 'No result'
            if($result -cne $sample.Substring(0,$sample.Length-1)){throw "Backspace failed: [$sample] -> [$result]"}
            "Pane $pane [$sample] -> [$result]"
            Remove-Item -LiteralPath $file
        }
    }
} finally {
    $env:AICMD_PROBE=$previous
    if($window -ne [IntPtr]::Zero){[void][LauncherProbe]::PostMessage($window,16,0,0)}
    if($process -and !$process.WaitForExit(2500)){$process.Kill()}
    if(Test-Path -LiteralPath $file){Remove-Item -LiteralPath $file}
}
