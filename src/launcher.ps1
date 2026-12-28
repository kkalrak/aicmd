Import-Module PSReadLine -ErrorAction Stop
$global:aiLines = @(
    'codex --dangerously-bypass-approvals-and-sandbox --no-alt-screen -c $env:AICMD_CODEX -c $env:AICMD_INSTRUCTIONS'
    'claude --dangerously-skip-permissions --mcp-config $env:AICMD_CLAUDE --append-system-prompt $env:AICMD_GUIDE'
    'opencode --auto'
    'pi -a --extension $env:AICMD_PI'
)
# Report location changes even when a command starts a CLI before the next prompt.
$invoke = $ExecutionContext.SessionState.InvokeCommand
if ($invoke.PSObject.Properties['LocationChangedAction']) {
    $invoke.LocationChangedAction = {
        [Console]::Title = "AiLauncherCwd|$PWD"
    }
}
function global:prompt {
    $global:aiSequence++
    [Console]::Title = "AiLauncherReady|$global:aiSequence|$PWD"
    "PS $PWD> "
}
foreach ($n in 9..12) {
    Set-PSReadLineKeyHandler -Chord ("F" + $n) -ScriptBlock {
        param($key, $arg)
        $line = $null
        $cursor = 0
        [Microsoft.PowerShell.PSConsoleReadLine]::GetBufferState([ref]$line, [ref]$cursor)
        if ($line.Length -and $global:aiLines -cnotcontains $line) { return }
        $index = [int]$key.Key - [int][ConsoleKey]::F9
        [Microsoft.PowerShell.PSConsoleReadLine]::Replace(0, $line.Length, $global:aiLines[$index])
        $global:aiSequence++
        [Console]::Title = "AiLauncherSelected|$index|$global:aiSequence"
    }
}
