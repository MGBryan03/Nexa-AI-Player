$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)
foreach ($Tool in @("bun", "cargo", "rustc", "git")) {
    if (-not (Get-Command $Tool -ErrorAction SilentlyContinue)) { throw "$Tool não encontrado. Instale os pré-requisitos indicados em docs/windows.md." }
}
bun run test -- --maxWorkers=2
if ($LASTEXITCODE -ne 0) { throw "Testes TypeScript falharam." }
bunx tsc --noEmit
if ($LASTEXITCODE -ne 0) { throw "Verificação de tipos falhou." }
bun run backend:test
if ($LASTEXITCODE -ne 0) { throw "Testes Python falharam." }
bun run desktop:check
if ($LASTEXITCODE -ne 0) { throw "Verificação Tauri falhou." }
cargo test --manifest-path src-tauri/Cargo.toml --jobs 2
if ($LASTEXITCODE -ne 0) { throw "Testes Rust falharam." }
Write-Host "Verificações concluídas. Execute bun run desktop:dev para validar a janela e bun run desktop:build para compilar."
