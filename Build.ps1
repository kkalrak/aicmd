[CmdletBinding()]
param([switch]$Test, [string]$OutputDir = 'dist')
$ErrorActionPreference = 'Stop'
Push-Location -LiteralPath $PSScriptRoot
try {
    # portable-pty loads ConPTY from the executable directory when present.
    $version = '1.25.261218001'
    $package = "target\conpty-$version.zip"
    $hash = '86E2D70F26646B6D717471D31D3C66651DE9C2D96FD3E893A798E1682C9054ED'
    New-Item -Type Directory -Path target,$OutputDir -Force | Out-Null
    $out = (Resolve-Path -LiteralPath $OutputDir).Path
    $vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
    $crt = $env:VCToolsRedistDir
    if (!$crt -and (Test-Path -LiteralPath $vswhere)) {
        $vs = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
        if ($vs) {
            $crt = Get-ChildItem -LiteralPath "$vs\VC\Redist\MSVC" -Directory |
                Where-Object { $_.Name -match '^\d+\.\d+\.\d+$' } |
                Sort-Object { [version]$_.Name } -Descending | Select-Object -First 1 -ExpandProperty FullName
        }
    }
    if (!$crt) { throw 'Install the Visual C++ x64 build tools or set VCToolsRedistDir.' }
    $runtime = Get-ChildItem -Path "$crt\x64\Microsoft.VC*.CRT" -Directory | Select-Object -First 1
    if (!$runtime) { throw 'Missing x64 Visual C++ redistributable CRT directory.' }
    foreach ($dll in 'vcruntime140.dll','vcruntime140_1.dll') {
        Copy-Item -LiteralPath (Join-Path $runtime.FullName $dll) -Destination $out -Force
    }
    if (!(Test-Path -LiteralPath $package)) {
        $id = 'microsoft.windows.console.conpty'
        Invoke-WebRequest -UseBasicParsing "https://api.nuget.org/v3-flatcontainer/$id/$version/$id.$version.nupkg" -OutFile $package
    }
    if ((Get-FileHash -LiteralPath $package -Algorithm SHA256).Hash -ne $hash) {
        throw "Unexpected ConPTY package hash. Remove $package and retry."
    }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $archive = [IO.Compression.ZipFile]::OpenRead((Resolve-Path $package).Path)
    try {
        foreach ($path in 'runtimes/win-x64/native/conpty.dll','build/native/runtimes/x64/OpenConsole.exe') {
            $entry = $archive.GetEntry($path)
            $destination = Join-Path $out $entry.Name
            [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $destination, $true)
        }
    } finally { $archive.Dispose() }
    Copy-Item -LiteralPath ConPTY-LICENSE.txt -Destination $out -Force
    if ($Test) {
        cargo fmt --check
        if ($LASTEXITCODE) { throw "Formatting check failed" }
        cargo clippy --locked --release --all-targets -- -D warnings
        if ($LASTEXITCODE) { throw "Clippy failed" }
        $previousPath = $env:PATH
        try {
            $env:PATH = "$out;$previousPath"
            cargo test --release --locked
            if ($LASTEXITCODE) { throw "Tests failed" }
        } finally { $env:PATH = $previousPath }
    }
    cargo build --release --locked
    if ($LASTEXITCODE) { throw "Build failed" }
    Copy-Item -LiteralPath target\release\aicmd.exe -Destination "$out\aicmd.exe" -Force
    Get-Item -LiteralPath "$out\aicmd.exe" | Select-Object FullName, Length
} finally {
    Pop-Location
}
