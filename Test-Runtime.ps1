# Run in a disposable Cargo target so the normal debug and release builds stay intact.
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\Test-Window.ps1"
$target = Join-Path $PSScriptRoot "target\runtime-test-$([guid]::NewGuid())"
$bin = Join-Path $target 'debug'
$files = 'conpty.dll','OpenConsole.exe','vcruntime140.dll','vcruntime140_1.dll','ConPTY-LICENSE.txt'
function Invoke-TestBuild {
    cargo build --locked --target-dir $target
    if ($LASTEXITCODE) { throw 'Cargo build failed' }
}
Push-Location -LiteralPath $PSScriptRoot
try {
    Invoke-TestBuild
    $exe = Join-Path $bin 'aicmd.exe'
    $app = Start-Process -FilePath $exe -ArgumentList powershell -WindowStyle Hidden -PassThru
    $window = [IntPtr]::Zero
    try {
        $window = Wait-LauncherCondition {
            if ($app.HasExited) { throw 'Early exit' }
            $h = [LauncherProbe]::Find($app.Id)
            $app.Refresh()
            if ($h -ne [IntPtr]::Zero -and $app.Modules.FileName -contains "$bin\conpty.dll") { $h }
        } 'ConPTY not loaded from the build directory'
        foreach ($file in 'vcruntime140.dll','vcruntime140_1.dll') {
            if ($app.Modules.FileName -notcontains "$bin\$file") { throw "Missing local $file" }
        }
        & .\Build.ps1 -RuntimeDirectory $bin
        if ($app.HasExited) { throw 'Runtime refresh stopped AiCmd' }
        'PASS refresh while loaded'
    } finally {
        if ($window -ne [IntPtr]::Zero) { [void][LauncherProbe]::PostMessage($window,16,0,0) }
        if (!$app.WaitForExit(4000)) { $app.Kill(); throw 'Test process did not close' }
    }
    foreach ($file in $files) {
        $path = Join-Path $bin $file
        $expected = (Get-FileHash -LiteralPath $path).Hash
        Move-Item -LiteralPath $path -Destination $target
        Invoke-TestBuild
        if ((Get-FileHash -LiteralPath $path).Hash -ne $expected) { throw "Failed to restore $file" }
        "PASS restored $file"
    }
    $stamp = (Get-Item -LiteralPath $exe).LastWriteTimeUtc
    Invoke-TestBuild
    if ((Get-Item -LiteralPath $exe).LastWriteTimeUtc -ne $stamp) { throw 'Unexpected rebuild' }
    'PASS unchanged build'
} finally {
    try {
        if (Test-Path -LiteralPath $target) { cargo clean --target-dir $target }
    } finally { Pop-Location }
}
