# Relatório — Fase 06.2: Consolidação definitiva do gerenciamento de recursos

**Versão:** 0.6.2
**Data:** 2026-12-07
**Base:** `e9f02c7e1bf3888c869ac7d0c42a33e6a524e05d` (v0.6.1)
**Escopo:** itens 5–11 do documento `Nexa_AI_Player_Fase_06_2.pdf`, sem criar novos módulos e sem reconstruir o motor adaptativo.

---

## 1. O que foi feito (itens 5–11)

| Item | Entrega |
| --- | --- |
| 5 | Polling removido da `ResourcesPage`: estado operacional na store Zustand, uma única carga HTTP inicial, sem polling paralelo com WS desconectado, última amostra exibida como desatualizada. |
| 6 | Contratos Rust e Zod tipados equivalentes aos schemas Pydantic (7 contratos + `ResourceStreamSummary` + diagnósticos). Eliminados `Option<Value>` (recursos), `z.record(z.unknown())` e `Record<string, unknown>`. `get_stream_summary` agora popula `budget` e `scheduler`. |
| 7 | IPC: GETs tipados, `/api/v1/resources/diagnostics` na allowlist, validação de corpos POST (select/profile/policies/pause/resume), permissões Tauri verificadas — `backend_post` segue restrito à janela principal, sem ampliação. |
| 8 | `FALLBACK_BASE_URL` removido de `resourcesApi.ts`; erro claro no ambiente web; token de sessão nunca tratado no módulo; validação Zod em todas as respostas. |
| 9 | Workload Scheduler consolidado: validação de estimativas, política conservadora para RAM desconhecida, guardas de ciclo de vida, reavaliação da fila em redução de orçamento, cancelamento idempotente, shutdown idempotente com liquidação garantida. Bug latente corrigido (futures pendentes de tarefas canceladas antes do primeiro passo). |
| 10 | Testes: 16 novos cenários Python + 5 novos testes frontend (vitest) + 3 novos testes Rust. |
| 11 | Este relatório + padronização da versão 0.6.2 (`tauri.conf.json`, `Cargo.toml`/`Cargo.lock`, `backend_bridge.rs`, `backendBridge.ts`, `schemas/resources.py`, READMEs, `RELEASE_NOTES_v0.6.2.md`). |

---

## 2. Medições reais

Ambiente de medição: VM Linux desta etapa (Python 3.12.3, pytest 8.3.4), métricas de hardware **sintéticas** (mesmas fakes da suíte de testes — CPU 25%, RAM 16 GB, VRAM 8 GB). Os números abaixo são do backend Python em processo; não são medições de hardware Windows real.

### 2.1 Tempo de avaliação da política (`evaluate_once`)

Script: `/tmp/fase062_measure.py` (não versionado; usa `StubMetricsProvider` de `backend/tests/test_resources_phase06.py`).

| Métrica | Valor |
| --- | --- |
| Avaliações | 200 consecutivas |
| Média | **0,174 ms** |
| p50 | 0,164 ms |
| p95 | 0,229 ms |
| Máx | 0,520 ms |

### 2.2 Memória do processo backend (RSS)

| Momento | RSS (ru_maxrss) |
| --- | --- |
| Após `engine.start()` | 67,8 MB |
| Após 200 avaliações | 67,9 MB |
| Após registrar 600 decisões | 68,7 MB |
| Final (após `stop()`) | 68,7 MB |

> O RSS inclui o interpretador Python + módulos importados do app; não é a memória isolada do engine. O crescimento de 67,8 → 68,7 MB ao registrar 600 decisões é compatível com o teto de histórico (abaixo).

### 2.3 Histórico de decisões (teto de 500)

| Métrica | Valor |
| --- | --- |
| Decisões registradas | 600 |
| `total_recorded` | 600 |
| Retornadas (`limit=1000`) | **500** |
| `max_history` | 500 |

O teto é aplicado na escrita (o registro mais antigo é descartado); o contador total segue acumulando.

### 2.4 Stream summary (item 6)

`get_stream_summary` após `evaluate_once`: `budget=OK`, `scheduler=OK`, `evaluation_sequence=202`, `contract_version=0.6.2`. Antes desta fase, `budget` e `scheduler` vinham como `null`.

### 2.5 Estabilidade

| Verificação | Resultado |
| --- | --- |
| Suíte Python (`pytest backend/tests`) | **52 passed** em 2,68 s (1 warning de depreciação do `starlette/testclient`, pré-existente) |
| Suíte frontend (`vitest run`) | **100 passed** (16 arquivos) em ~21 s |
| `tsc --noEmit` | Apenas 2 erros pré-existentes em `src/components/HardwareTelemetryPanel.tsx` (arquivo não tocado nesta fase); zero erros nos arquivos alterados |
| `eslint` (arquivos tocados) | Limpo (após `--fix` de formatação prettier e 1 correção de `catch` vazio pré-existente) |
| `ruff check backend` | 10 erros **pré-existentes** (imports não usados em `providers_windows.py` e `resource_manager.py`; E402/E702 em `test_hardware_phase5.py`) — nenhum em arquivo alterado por esta fase |
| Scheduler após `stop()` | `lifecycle_state=STOPPED` |
| Processos órfãos | Nenhum processo `uvicorn`/`nexa-backend` restante após os testes (`ps aux`, 2026-12-07) |

---

## 3. Pendente de homologação (não medido aqui — sem números inventados)

| Item | Motivo | Como validar |
| --- | --- | --- |
| Build Tauri / instalador Windows NSIS | Alvo Windows; esta VM é Linux e não tem `cargo` | `cargo build` / `bun run tauri:build` no Windows; preencher artefato e SHA-256 em `RELEASE_NOTES_v0.6.2.md` |
| Testes Rust (`cargo test`) | Sem `cargo` nesta VM | Rodar `cargo test` no Windows; inclui os 3 novos testes (allowlist diagnostics, validação POST, contrato de telemetria) |
| Overhead real de CPU/RAM em hardware Windows | Métricas sintéticas nesta VM | Rodar o backend no Windows com hardware real e comparar RSS/CPU com e sem o engine de recursos |
| Tempo de avaliação sob pressão real (CPU/RAM/VRAM altos, throttling) | Cenários sintéticos apenas | Exercitar os perfis sob carga real e registrar `last_evaluation_duration_ms` / `avg_evaluation_duration_ms` do endpoint `/diagnostics` |
| Estabilidade de longa duração (sessões de horas, reconexões WS) | Não executado | Sessão longa no desktop com o app em uso real; verificar `evaluation_count`, ausência de vazamento (RSS ao longo do tempo) e zero processos órfãos após fechar o app |

---

## 4. Arquivos alterados (resumo)

**Backend Python:** `backend/app/services/resources/workload_scheduler.py`, `backend/app/services/resources/resource_manager.py`, `backend/app/schemas/resources.py`, `backend/app/core/config.py`, `backend/tests/test_resources_phase06.py`, `backend/tests/test_api_and_hardware.py`, `backend/tests/test_auth_and_websocket.py`, `backend/tests/test_stability_and_lifecycle.py`.

**Frontend:** `src/types/resources.ts`, `src/shared/backendBridge.ts`, `src/shared/backendBridge.test.tsx`, `src/stores/useBackendStore.ts`, `src/pages/ResourcesPage.tsx`, `src/services/resourcesApi.ts`, `src/telemetry/monitoring-page.tsx`.

**Rust/Tauri:** `src-tauri/src/backend_bridge.rs`, `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock`, `src-tauri/tauri.conf.json`.

**Docs:** `docs/relatorio-fase-06.md` (este arquivo), `RELEASE_NOTES_v0.6.2.md`, `README.md`, `backend/README.md`.
