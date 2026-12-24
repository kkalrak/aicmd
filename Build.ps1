[CmdletBinding()]
param([switch]$Test)
$ErrorActionPreference = 'Stop'
Push-Location -LiteralPath $PSScriptRoot
try {
    # portable-pty loads ConPTY from the executable directory when present.
    $version = '1.25.261218001'
    $package = "target\conpty-$version.zip"
    $hash = '86E2D70F26646B6D717471D31D3C66651DE9C2D96FD3E893A798E1682C9054ED'
    New-Item -Type Directory -Path target,dist -Force | Out-Null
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
            $destination = Join-Path "$PSScriptRoot\dist" $entry.Name
            [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $destination, $true)
        }
    } finally { $archive.Dispose() }
    Copy-Item -LiteralPath ConPTY-LICENSE.txt -Destination dist -Force
    if ($Test) {
        cargo fmt --check
        if ($LASTEXITCODE) { throw "Formatting check failed" }
        cargo clippy --locked --release --all-targets -- -D warnings
        if ($LASTEXITCODE) { throw "Clippy failed" }
        $previousPath = $env:PATH
        try {
            $env:PATH = "$PSScriptRoot\dist;$previousPath"
            cargo test --release --locked
            if ($LASTEXITCODE) { throw "Tests failed" }
        } finally { $env:PATH = $previousPath }
    }
    cargo build --release --locked
    if ($LASTEXITCODE) { throw "Build failed" }
    Copy-Item -LiteralPath target\release\aicmd.exe -Destination dist\aicmd.exe -Force
    Get-Item -LiteralPath dist\aicmd.exe | Select-Object FullName, Length
} finally {
    Pop-Location
}
