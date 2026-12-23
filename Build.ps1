[CmdletBinding()]
param([switch]$Test)
$ErrorActionPreference = 'Stop'
Push-Location -LiteralPath $PSScriptRoot
try {
    if ($Test) {
        cargo fmt --check
        if ($LASTEXITCODE) { throw "Formatting check failed" }
        cargo clippy --locked --release --all-targets -- -D warnings
        if ($LASTEXITCODE) { throw "Clippy failed" }
        cargo test --release --locked
        if ($LASTEXITCODE) { throw "Tests failed" }
    }
    cargo build --release --locked
    if ($LASTEXITCODE) { throw "Build failed" }
    New-Item -Type Directory -Path dist -Force | Out-Null
    Copy-Item -LiteralPath target\release\aicmd.exe -Destination dist\aicmd.exe -Force
    Get-Item -LiteralPath dist\aicmd.exe | Select-Object FullName, Length
} finally {
    Pop-Location
}
