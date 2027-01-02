param([string]$Exe = "$PSScriptRoot\dist\aicmd.exe")
$ErrorActionPreference='Stop'
. "$PSScriptRoot\Test-Window.ps1"
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System.Runtime.InteropServices;
public class CopyProbe {
 [DllImport("user32.dll")] public static extern uint GetClipboardSequenceNumber();
 [DllImport("user32.dll")] public static extern bool OpenClipboard(System.IntPtr owner);
 [DllImport("user32.dll")] public static extern bool CloseClipboard();
}
'@
function Invoke-SelectionCopy([IntPtr]$Pane,[int]$column,[int]$row,[switch]$BlockFirstCopy){
    $before=[CopyProbe]::GetClipboardSequenceNumber()
    $end=(6+8*$column)+65536*(7+19*$row)
    [void][LauncherProbe]::PostMessage($Pane,0x201,1,(6+65536*7))
    [void][LauncherProbe]::PostMessage($Pane,0x200,1,$end)
    [void][LauncherProbe]::PostMessage($Pane,0x202,0,$end)
    if($BlockFirstCopy){
        # Keep the clipboard busy past the retry limit. The next Ctrl+C must
        # copy the same selection without another drag or a shell interrupt.
        if(![CopyProbe]::OpenClipboard([IntPtr]::Zero)){throw 'Could not hold clipboard for test'}
        try {
            [void][LauncherProbe]::PostMessage($Pane,0x102,3,0)
            Start-Sleep -Milliseconds 200
        } finally { [void][CopyProbe]::CloseClipboard() }
    }
    [void][LauncherProbe]::PostMessage($Pane,0x102,3,0)
    Start-Sleep -Milliseconds 450
    $script:written=[CopyProbe]::GetClipboardSequenceNumber()
    if($before -eq $script:written){throw 'Selection did not reach clipboard'}
    [Windows.Forms.Clipboard]::GetText()
}
$process=Start-Process -FilePath $Exe -ArgumentList codex -WindowStyle Hidden -PassThru
$window=[IntPtr]::Zero
$written=$null
try {
    $window=Wait-LauncherCondition { $h=[LauncherProbe]::Find($process.Id); if($h -ne [IntPtr]::Zero -and [LauncherProbe]::Panes($h).Length -eq 2){$h} } 'Missing panes'
    $panes=[LauncherProbe]::Panes($window)
    Start-Sleep -Seconds 2
    $saved=New-Object Windows.Forms.DataObject
    $original=[Windows.Forms.Clipboard]::GetDataObject()
    if($original){
        foreach($fmt in $original.GetFormats($false)){
            $data=$original.GetData($fmt,$false)
            if($null -ne $data){$saved.SetData($fmt,$false,$data)}
        }
    }
    foreach($pane in $panes){
        $text=Invoke-SelectionCopy $pane 1 0
        if($text -cne 'PS'){throw "Unexpected prompt selection length $($text.Length)"}
        "Pane $pane copied PS"
    }
    $text=Invoke-SelectionCopy $panes[0] 1 0 -BlockFirstCopy
    if($text -cne 'PS'){throw 'Lost selection after clipboard contention'}
    'Selection preserved after blocked copy'
    [LauncherProbe]::TypeLine($panes[0],'1..80 | ForEach-Object { "wheel-$_" }')
    Start-Sleep -Milliseconds 900
    $beforeWheel=Invoke-SelectionCopy $panes[0] 10 0
    [LauncherProbe]::Wheel($panes[1],$panes[0],120)
    Start-Sleep -Milliseconds 200
    $afterWheel=Invoke-SelectionCopy $panes[0] 10 0
    if($beforeWheel -notmatch '^wheel-(\d+)' -or $afterWheel.Trim() -ne "wheel-$([int]$Matches[1]-3)"){throw 'Pointer scroll did not move three lines'}
    "Left scroll: $beforeWheel -> $afterWheel"
    [LauncherProbe]::TypeLine($panes[1],'')
    $agent=Wait-LauncherCondition {
        Find-LauncherAgent $process.Id '^codex.*\.exe$'
    } 'Codex failed to start'
    Start-Sleep -Seconds 3
    if($agent.CommandLine -notmatch '--no-alt-screen'){throw 'Codex inline mode missing'}
    $draft='AiCmdWheelDraft731'
    foreach($ch in $draft.ToCharArray()){[void][LauncherProbe]::PostMessage($panes[1],0x102,[int]$ch,0)}
    Start-Sleep -Milliseconds 650
    $text=Invoke-SelectionCopy $panes[1] 70 33
    if(!$text.Contains($draft)){throw 'Draft missing before wheel'}
    foreach($delta in 120,120,120,-120,-120,-120){
        [LauncherProbe]::Wheel($panes[1],$panes[1],$delta)
        Start-Sleep -Milliseconds 90
    }
    $text=Invoke-SelectionCopy $panes[1] 70 33
    if(!$text.Contains($draft)){throw 'Draft changed after wheel'}
    'Codex draft preserved after six wheel inputs'
    for($i=0;$i -lt 2;$i++){
        $text=Invoke-SelectionCopy $panes[1] 50 18
        if(!$text.Trim()){throw 'Empty agent selection'}
        "Copied $($text.Length) characters from agent"
    }
    Start-Sleep -Milliseconds 800
    if(!(Get-Process -Id $agent.ProcessId -ErrorAction SilentlyContinue)){throw 'Codex stopped'}
    "Codex PID $($agent.ProcessId) still running"
} finally {
    if($written -and $written -eq [CopyProbe]::GetClipboardSequenceNumber()){
        if($original){[Windows.Forms.Clipboard]::SetDataObject($saved,$true)}else{[Windows.Forms.Clipboard]::Clear()}
    }
    if($window -ne [IntPtr]::Zero){[void][LauncherProbe]::PostMessage($window,16,0,0)}
    if(!$process.WaitForExit(2500)){$process.Kill()}
}
