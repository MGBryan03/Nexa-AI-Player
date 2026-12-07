# Nexa AI Player — Release Notes v0.6.2

**Data:** 2026-12-07
**Plataforma:** Windows x64 (NSIS Setup)
**Artefato:** `Nexa AI Player_0.6.2_x64-setup.exe` — **pendente de build** (ver nota abaixo)
**SHA-256:** pendente de build (ver nota abaixo)

> **Nota:** o build Tauri (alvo Windows NSIS) não foi executado nesta etapa — o ambiente de implementação é Linux e não possui `cargo`/toolchain Rust nem alvo Windows. O artefato e o hash serão preenchidos após o build na máquina Windows. Nada aqui foi inventado: sem build, não há tamanho nem hash.

---

## Principais Melhorias e Correções

### 1. Remoção definitiva do polling na tela de Recursos
* **Estado na store Zustand (`0.6.2`)**: status, orçamento, perfis, decisões e consumidores vivem em `useBackendStore`; a `ResourcesPage` não mantém estado operacional próprio nem `setInterval`. Uma única carga HTTP inicial (`refreshResources`) e, a partir daí, tudo chega pelo WebSocket.
* **Sem polling paralelo com WS desconectado**: quando o WebSocket cai, a última amostra válida continua exibida com selo de desatualizada; a reconexão central assume — nenhum mecanismo de coleta paralelo é criado.
* **Sessão descartada**: resumos de telemetria de sessão anterior são ignorados; o orçamento só é substituído quando o resumo traz o objeto completo.

### 2. Contratos Rust e Zod tipados, equivalentes aos schemas Pydantic
* **Fim do `Option<Value>` / `z.record(z.unknown())` / `Record<string, unknown>`**: os 7 contratos de recursos (`ResourceStatusResponse`, `ResourceBudgetResponse`, `ResourceProfilesResponse`, `ResourceWorkloadsResponse`, `ResourceDecisionsResponse`, `ResourcePolicyConfig`, `ResourceDiagnosticsResponse`) e o `ResourceStreamSummary` agora têm structs Rust tipadas e schemas Zod com `contract_version` literal `0.6.2`.
* **Validação no Rust Bridge**: `parse_and_validate_telemetry_packet` rejeita resumo de recursos com `contract_version` divergente ou `evaluation_sequence` inválida; respostas GET/POST de recursos são desserializadas em structs tipadas.
* **Versão padronizada (`0.6.2`)**: backend Python, Rust Bridge (`EXPECTED_BACKEND_VERSION` / `EXPECTED_PROTOCOL_VERSION`), `Cargo.toml`, `Cargo.lock`, `tauri.conf.json`, `backendBridge.ts` e READMEs.

### 3. Segurança do IPC
* **GET tipados**: `profiles`, `workloads`, `policies` e `diagnostics` deixam de usar `Value` genérico.
* **`/api/v1/resources/diagnostics` na allowlist**: incluído em `validate_get_endpoint`.
* **Validação de corpos POST**: `profile/select` e `profile` exigem `mode` válido (`Automatic`/`Manual`) e perfil conhecido quando `Manual`; `policies` valida intervalos (`windows_ram_reserve_mb` 512–32768, `vram_reserve_mb` 128–16384); `pause`/`resume` rejeitam corpo.
* **Permissões Tauri**: `backend_post` continua como comando de `invoke` central, restrito à janela principal (`main-minimal`), sem ampliação de permissões.

### 4. Remoção do fallback HTTP (`FALLBACK_BASE_URL`)
* `src/services/resourcesApi.ts` não contém mais `http://127.0.0.1:8765` embutido. No ambiente web, as chamadas lançam `BackendUnavailableError` com mensagem clara; o token de sessão nunca é tratado neste módulo; todas as respostas passam por validação Zod.

### 5. Workload Scheduler consolidado
* **Validação de estimativas**: rejeita valores negativos, `NaN`, infinitos e não numéricos (`InvalidTaskEstimateError`).
* **RAM desconhecida**: política conservadora — cargas pesadas (≥ 256 MB) não são admitidas sem RAM conhecida.
* **Ciclo de vida**: `initialize()` rejeita quando há tarefas ativas ou o scheduler está `INITIALIZING`/`STOPPING`; redução de orçamento reavalia a fila; cancelamento repetido não conta duas vezes; `shutdown()` idempotente garante liquidação/cancelamento de todas as tarefas.
* **Correção de bug latente**: tarefas canceladas antes do primeiro passo do loop ficavam com `future` pendente para sempre (reserva vazava). Correção com callback `done` em cada runner + liquidação explícita no `shutdown()`.

### 6. Testes
* **Python — 52 testes passando**: 16 novos cenários em `backend/tests/test_resources_phase06.py` (saturação P0, RAM insuficiente/desconhecida, VRAM desconhecida, reservas simultâneas, liberação de reserva em cancel/timeout/falha, pausa durante execução, init durante execução, shutdown+restart, starvation P4, estimativas inválidas, perfil manual sob emergência, contrato de stream inválido).
* **Frontend — 100 testes passando (vitest)**: 5 novos em `src/shared/backendBridge.test.tsx` (rejeição Zod de payloads inválidos, validação de POSTs, `applyResourceTelemetry`, `ResourcesPage` sem polling).
* **Rust — 3 novos testes** (`allowlist` com diagnostics, validação de corpo POST, contrato de telemetria de recursos) — **não executados aqui** (sem `cargo` nesta VM; rodar `cargo test` no Windows antes do release).

---

## Verificação de Integridade (PowerShell)

```powershell
# Preencher após o build Windows:
# (Get-FileHash "Nexa AI Player_0.6.2_x64-setup.exe" -Algorithm SHA256).Hash -eq "<SHA256>"
```

## Medições

Ver `docs/relatorio-fase-06.md` — medições reais desta etapa (tempo de avaliação de política, RSS do backend, teto de 500 decisões no histórico, estabilidade e processos órfãos) e itens marcados como pendentes de homologação nativa.
