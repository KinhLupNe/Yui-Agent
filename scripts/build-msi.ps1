# Build Yui's installer (phase 7): yui.exe and the bar in one .msi.
# Run from the repo root in PowerShell. Needs the Tauri CLI once:
#   cargo install tauri-cli --version "^2" --locked
# WiX is fetched by the Tauri CLI the first time it bundles.
$ErrorActionPreference = "Stop"
cargo build --release -p yui-cli
Push-Location apps/yui-bar
try {
    cargo tauri build --config tauri.msi.conf.json
} finally {
    Pop-Location
}
Get-ChildItem apps/yui-bar/target/release/bundle/msi/*.msi | ForEach-Object { Write-Host "Installer: $($_.FullName)" }
