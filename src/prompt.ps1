Import-Module PSReadLine -ErrorAction Stop
$global:aiSeq = 0
$global:aiId = 0
function global:prompt {
    $ok = $?
    $code = $global:LASTEXITCODE
    if ($ok -or !$code) { $code = 0 }
    if (!$ok -and $code -eq 0) { $code = 1 }
    $global:aiSeq++
    [Console]::Title = "AiCmd|$global:aiSeq|$global:aiId|$code|$PWD"
    $global:aiId = 0
    "PS $PWD> "
}
Set-PSReadLineKeyHandler -Chord F11 -ScriptBlock {
    $global:aiEcho++
    [Console]::Title = "AiEcho|$global:aiEcho"
}
Set-PSReadLineKeyHandler -Chord F12 -ScriptBlock {
    if (![IO.File]::Exists($env:AICMD_REQUEST)) { return }
    $req = [IO.File]::ReadAllText($env:AICMD_REQUEST) | ConvertFrom-Json
    [IO.File]::Delete($env:AICMD_REQUEST)
    $line = $null
    $cursor = 0
    [Microsoft.PowerShell.PSConsoleReadLine]::GetBufferState([ref]$line,[ref]$cursor)
    if ($line.Length) {
        [Console]::Title = "AiBusy|$($req.id)"
        return
    }
    $global:aiId = $req.id
    $global:LASTEXITCODE = 0
    [Microsoft.PowerShell.PSConsoleReadLine]::Insert("Write-Host '[ai:$global:aiId]'; " + $req.command)
    [Microsoft.PowerShell.PSConsoleReadLine]::AcceptLine()
}
