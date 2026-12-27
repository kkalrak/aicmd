Add-Type @'
using System;
using System.Runtime.InteropServices;
using System.Collections.Generic;
public class LauncherProbe {
 [StructLayout(LayoutKind.Sequential)] public struct Rect {public int L,T,R,B;}
 [DllImport("user32.dll")] static extern IntPtr FindWindowEx(IntPtr p,IntPtr a,string c,string t);
 [DllImport("user32.dll")] static extern int GetWindowThreadProcessId(IntPtr h,out int id);
 [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h,out Rect r);
 [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr h,out Rect r);
 public static void Wheel(IntPtr recipient,IntPtr pane,int delta) {
    Rect r; GetWindowRect(pane,out r);
    int x=(r.L+r.R)/2, y=(r.T+r.B)/2;
    PostMessage(recipient,0x20a,(IntPtr)(delta<<16),(IntPtr)((x&65535)|(y<<16)));
 }
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);
 public static IntPtr Find(int pid) {
 IntPtr h=IntPtr.Zero;
 while((h=FindWindowEx(IntPtr.Zero,h,"AiCmdMain",null))!=IntPtr.Zero){
 int id; GetWindowThreadProcessId(h,out id); if(id==pid)return h;
 } return h;
 }
 public static IntPtr[] Panes(IntPtr parent) {
 List<IntPtr> panes=new List<IntPtr>(); IntPtr h=IntPtr.Zero;
 while((h=FindWindowEx(parent,h,"AicmdPane",null))!=IntPtr.Zero) panes.Add(h);
 panes.Sort((a,b)=>{Rect x,y;GetWindowRect(a,out x);GetWindowRect(b,out y);return x.L.CompareTo(y.L);});
 return panes.ToArray();
 }
 public static void Click(IntPtr parent,int index){
 Rect r;GetClientRect(parent,out r);
 int start=r.R/2+3;
 int x=start+(r.R-start)*(2*index+1)/8;
 IntPtr xy=(IntPtr)((51<<16)|x);
 PostMessage(parent,0x201,(IntPtr)1,xy);
 PostMessage(parent,0x202,IntPtr.Zero,xy);
 }
 public static void TypeLine(IntPtr h,string s){
 foreach(char c in s+"\r") if(!PostMessage(h,0x102,(IntPtr)c,IntPtr.Zero))throw new Exception("WM_CHAR");
 }
}
'@
function Wait-LauncherCondition([scriptblock]$Probe,[string]$Reason){
    $deadline=[DateTime]::UtcNow.AddSeconds(35)
    do {
        $value=& $Probe
        if($value){return $value}
        Start-Sleep -Milliseconds 120
    }while([DateTime]::UtcNow -lt $deadline)
    throw $Reason
}

# npm launchers can insert cmd.exe and node.exe between PowerShell and the CLI.
function Find-LauncherAgent([int]$AppId,[string]$NamePattern,[string]$CommandPattern='.') {
    $shells=Get-CimInstance Win32_Process -Filter "ParentProcessId=$AppId" |
        Where-Object Name -Match '^(powershell|pwsh)\.exe$'
    foreach ($shell in $shells) {
        $parents=@($shell.ProcessId)
        while ($parents.Count) {
            $children=Get-CimInstance Win32_Process -Filter ('ParentProcessId='+($parents -join ' OR ParentProcessId='))
            foreach ($child in $children) {
                if ($child.Name -match $NamePattern -and $child.CommandLine -match $CommandPattern) {
                    return ($child | Select-Object ProcessId,Name,CommandLine,@{Name='ShellId';Expression={$shell.ProcessId}})
                }
            }
            $parents=@($children | Where-Object Name -Match '^(cmd|node)\.exe$' | Select-Object -ExpandProperty ProcessId)
        }
    }
}
