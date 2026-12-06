$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)
bun run desktop:build
if ($LASTEXITCODE -ne 0) { throw "Compilação desktop falhou. Consulte docs/windows.md." }
Get-ChildItem "src-tauri/target/release/bundle/nsis" -Filter "*.exe"
