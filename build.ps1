$ErrorActionPreference = 'Stop'

$cargo = (Get-Command cargo -ErrorAction SilentlyContinue).Source
if (-not $cargo) { throw "cargo not found. Install Rust from https://rustup.rs and reopen the terminal." }

Push-Location $PSScriptRoot
try {
    & $cargo build --release
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed: $LASTEXITCODE" }
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'target\release\arke-quick-switch.exe') `
              -Destination (Join-Path $PSScriptRoot 'ArkeQuickSwitch.exe') -Force
    Write-Host "Built ArkeQuickSwitch.exe"
} finally {
    Pop-Location
}
