param([string]$Exe = "$PSScriptRoot\dist\aicmd.exe")
$ErrorActionPreference='Stop'
. "$PSScriptRoot\Test-Window.ps1"
$file=Join-Path $env:TEMP ("aicmd-input-"+[guid]::NewGuid()+".txt")
$previous=$env:AICMD_PROBE
$env:AICMD_PROBE=$file
$window=[IntPtr]::Zero
try {
    $process=Start-Process -FilePath $Exe -ArgumentList powershell -WorkingDirectory $PSScriptRoot -WindowStyle Hidden -PassThru
    $window=Wait-LauncherCondition { $h=[LauncherProbe]::Find($process.Id); if($h -ne [IntPtr]::Zero -and [LauncherProbe]::Panes($h).Length -eq 2){$h} } 'Missing panes'
    $right=[LauncherProbe]::Panes($window)[1]
    Start-Sleep -Seconds 2
    [LauncherProbe]::TypeLine($right,'node .\Test-Input.js')
    Wait-LauncherCondition { if(Test-Path -LiteralPath $file){ (Get-Content -LiteralPath $file -Raw -Encoding UTF8) -match '(PASS|FAIL)' } } 'Input test timed out'
    if(!((Get-Content -LiteralPath $file -Raw) -match 'PASS')){throw 'Input test failed'}
} finally {
    $env:AICMD_PROBE=$previous
    if($window -ne [IntPtr]::Zero){[void][LauncherProbe]::PostMessage($window,16,0,0)}
    if($process -and !$process.WaitForExit(2500)){$process.Kill()}
    if(Test-Path -LiteralPath $file){Get-Content -LiteralPath $file -Encoding UTF8;Remove-Item -LiteralPath $file}
}
