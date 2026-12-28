param([string]$Exe = "$PSScriptRoot\dist\aicmd.exe")
$ErrorActionPreference="Stop"
. "$PSScriptRoot\Test-Window.ps1"
$old=$env:AICMD_PROBE
$file=Join-Path $env:TEMP ("aicmd-browser-"+[guid]::NewGuid()+".txt")
$env:AICMD_PROBE=$file
$window=[IntPtr]::Zero
try {
    $app=Start-Process -FilePath $Exe -ArgumentList powershell -WorkingDirectory $PSScriptRoot -WindowStyle Hidden -PassThru
    $window=Wait-LauncherCondition { $h=[LauncherProbe]::Find($app.Id); if($h -ne [IntPtr]::Zero -and [LauncherProbe]::Panes($h).Length -eq 2){$h} } 'Missing window'
    foreach($tag in 'first','second'){
        [void][LauncherProbe]::PostMessage($window,0x8014,66,1)
        Start-Sleep -Milliseconds 2200
        $right=[LauncherProbe]::Panes($window)[-1]
        [LauncherProbe]::TypeLine($right,"node .\Test-Browser.js $tag")
        $null=Wait-LauncherCondition {
            if(Test-Path -LiteralPath $file){
                $log=Get-Content -LiteralPath $file -Raw -Encoding UTF8
                if($log -match 'FAIL'){throw $log}
                $log.Contains("$tag READY")
            }
        } "$tag not ready"
    }
    $null=Wait-LauncherCondition {
        $log=Get-Content -LiteralPath $file -Raw -Encoding UTF8
        if($log -match 'FAIL'){throw $log}
        $log.Contains("first PASS") -and $log.Contains("second PASS")
    } "Isolation check timed out"
    "Browser MCP PASS (two independent webviews)"
} finally {
    if($window -ne [IntPtr]::Zero){[void][LauncherProbe]::PostMessage($window,16,0,0)}
    if($app -and !$app.WaitForExit(3000)){$app.Kill()}
    if(Test-Path -LiteralPath $file){Get-Content -LiteralPath $file;Remove-Item -LiteralPath $file}
    $env:AICMD_PROBE=$old
}
