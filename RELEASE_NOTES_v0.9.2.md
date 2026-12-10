# Nexa AI Player — Release Notes v0.9.2

**Data:** 2026-12-10
**Plataforma:** Windows x64 (NSIS Setup)
**Artefato:** `Nexa AI Player_0.9.2_x64-setup.exe` — tamanho e SHA-256 pendentes (build Release ainda não executado)
**SHA-256:** pendente

> **Nota:** esta etapa é a entrega da **Fase 09.2 — Integração definitiva de recursos e homologação confiável** (PDF da fase, v0.9.2, prioridade crítica, integração/segurança/medição, sem novos motores nem recursos visuais). Responde às duas correções obrigatórias da auditoria da Fase 09.1 (88/100, 10/12/2026): a integração do overlay com o Resource Registry (§9) e a correção do instrumento de benchmark antes de repetir a homologação. Os testes de frontend, o TypeScript e o build do frontend desktop foram executados e aprovados nesta VM (seção "Testes"); o Python, idem. O build Tauri Windows/NSIS, os testes Rust e a homologação física são pendentes no Windows do Miguel. Nada aqui foi inventado: os números de desempenho do benchmark 0.9.1 são um registro preliminar, com as ressalvas da auditoria, e não foram alterados.

---

## O que mudou (Fase 09.2 — por seção da especificação)

### §7 — Canal de negociação da captura corrigido (crítica)

- **Allowlist do bridge (`src-tauri/src/backend_bridge.rs`):** `validate_post_endpoint` aceita `POST /api/v1/resources/consumers/visual_capture/state` e `POST /api/v1/resources/consumers/floating_overlay/state` (rotas genéricas de consumidor continuam rejeitadas). `validate_post_body` valida o contrato das duas rotas; `fetch_authenticated_post` desserializa `ConsumerModuleEntry` nas duas — antes, o `_ => unreachable!()` abortaria o processo. A entrada Rust preserva `vram_estimated`, `session_generation` e `budget_revision` (antes descartados na re-serialização).
- **Diagnóstico (§7.2):** `grantState` na store de captura: UNKNOWN / PENDING / NEGOTIATED / LOCAL_FALLBACK / REJECTED / STALE / UNAVAILABLE. O fallback local é marcado como LOCAL_FALLBACK — nunca apresentado como concessão real.

### §8 — `floating_overlay` integrado ao Resource Registry (crítica)

- **Python:** o registro lista `floating_overlay` (P3) e não mais o id legado `overlay` (sem dupla contagem). `update_floating_overlay` (INITIALIZING concede o valor negociado; SUSPENDED retém; ENDED libera; geração obsoleta descartada; revisão só em mudança real) e o endpoint `POST /consumers/floating_overlay/state` (com token de sessão). As concessões de captura e overlay são independentes.
- **Rust:** `OverlayGrantIdentity` (sessão do backend, revisão do orçamento, admission id, sessão do overlay, geração), `OverlayGrantOutcome` (Applied/Discarded/Rejected), `OverlayGrantState` (Unknown/Negotiated/LocalFallback) e `PendingOverlayAdmission` (uso único). Fluxo de produção: admissão explícita → negociação P3 → concessão validada → janela criada só após admissão válida → reserva transferida admissão → sessão → liberação no encerramento. A concessão de `visual_capture` nunca é reutilizada para o overlay.
- **Frontend:** `resourcesApi.reportFloatingOverlayState`; `overlayService.requestAdmission` / `cancelAdmission` / `setResourceBudget`; `startOverlay` negocia antes de iniciar (admissão → INITIALIZING → concessão → `setResourceBudget` → `start(admissionId)` → ACTIVE; falha cancela a admissão e informa ENDED; backend indisponível → fallback local explícito; concessão insuficiente/obsoleta/descartada → início recusado). `stopOverlay` informa ENDED. `overlayService.start` exige o `admissionId`. Novos comandos IPC `overlay_request_admission`, `overlay_cancel_admission`, `overlay_set_resource_budget` (só na janela principal).

### §9 — Política de memória finalizada (crítica)

- **Sem concessão conhecida, sem janela:** `try_reserve()` recusa quando a concessão é desconhecida (antes, usava o teto de referência de 100 MiB e admitia a estimativa de 50 MiB sem negociação real). O teto de 100 MiB só vale como fallback local EXPLÍCITO — e nunca rebaixa uma concessão negociada.
- **`show()` respeita o orçamento:** recriar uma janela liberada exige `try_reserve()` — nenhum caminho de criação ignora a admissão.
- **Redução da concessão aplicada na hora:** se a concessão aplicada fica abaixo da estimativa de 50 MiB com janela ativa, a janela é destruída, a reserva liberada e o estado vai a Suspended — sem esperar o próximo tick.
- **Liberação sob CRITICAL independe da visibilidade:** janela oculta também é destruída/liberada sob CRITICAL; a ocultação manual é preservada.
- **Identidade completa em produção:** `require_full_grant_identity` (ativado em `main.rs`) exige `backend_session_id` + sessão com geração, ou admissão — concessão de backend anterior ou de outra sessão é descartada.

### §10 — Autorização consolidada

- `current_authorization_identity` revalida a origem E, para sessões CaptureBound, a captura associada (id + geração + janela + estado operacional).
- `get_snapshot()` valida identidade/autorização, serve o cache autorizado quando fresco, constrói novo caso contrário e devolve indisponibilidade quando não autorizado — sem emitir nem avançar o tick.
- `on_window_event` captura (sessão, geração, janela) sob UM bloqueio — evento obsoleto de sessão anterior com o mesmo Window ID é descartado.
- Eventos do Capture Manager ligados em produção (`capture://session-ended`, `capture://source-lost`, `capture://state-changed`); reconciliação periódica continua como complemento.

### §11 — Contadores do scheduler

- `OverlayDiagnostics` ganhou `snapshots_built`, `cache_hits`, `native_hardware_reads`, `rejected_snapshots`, `authorization_checks`, `configured_update_hz`, `observed_update_hz` (0,0 com menos de 2 emissões). Expostos via `diagnostics_to_ipc`.

### §12 — Instrumento de benchmark corrigido (alta)

- **`scripts/benchmark-fase-09.ps1` reescrito:** identificação pela árvore de PID (o PID do Nexa é a raiz; órfãos nunca somados). **Removido o `Stop-Process -Force` por porta 8765** (ocupante desconhecido → conflito registrado e aborto seguro; ocupante do Nexa → encerramento gerenciado). Métricas via `diagnostics.jsonl` (amostra ausente/velha > 5 s → `null` + `collection_error`). Modos `-Mode quick` (225 s, padrão) e `full` (75 min). Durações medidas pelo relógio; amostras brutas preservadas em `scripts/benchmark-raw-<mode>-<timestamp>.jsonl` (nunca apagado).
- **`scripts/merge_benchmark.py` reescrito:** só valores do coletor — frequência efetiva medida ou `null`; sessões abandonadas verificadas ou `null`; FPS/latência medidos ou `null`; ciclos reconstruídos dos eventos; cenário incompleto → `partial`; nunca preenche valores ausentes com números ideais. Saída padrão `docs/benchmark-fase-09-2-windows.json` (`installer_sha256`/`installer_artifact` ficam `null` até o build 0.9.2).
- **Exportador de diagnósticos no Rust (`src-tauri/src/benchmark_export.rs`, novo):** com `NEXA_BENCHMARK_EXPORT=1`, escreve JSON Lines em `<NEXA_BENCHMARK_DIR>/diagnostics.jsonl`: `run_start`, uma amostra por segundo e eventos de transição. Sem HTTP, sem tokens do bridge, sem servidor público. Erros de E/S nunca derrubam o aplicativo.
- **Validação sintética (Linux):** 3 cenários — A (quick limpo) → `completed_quick_validation`, 10/10 ciclos verificados; B (degradado) → `partial`; C (diagnósticos ausentes) → `partial`. Dois bugs encontrados e corrigidos. O PS1 não executa aqui (sem PowerShell na VM).

### §13/§14 — Modos de benchmark e ciclos

- **QUICK (225 s) valida o coletor; FULL (75 min) homologa estabilidade/desempenho.** Não repetir 75 min antes de validar o quick. Comparações só entre situações equivalentes; redução de perfil no meio do cenário é registrada. 10 ciclos mantidos, com registro individual por ciclo.

### §15 — Documentação

- Mojibake corrigido ("estabilidade cont?nua" → "contínua") no relatório (§21.19) e nas release notes v0.9.1. Passagens desatualizadas atualizadas (relatório §21.2 e §22.3). Benchmark 0.9.1 preservado como registro histórico preliminar — nenhum número alterado. Novos adendos escritos diretamente em UTF-8 e validados (0 caracteres de controle).

### §17 — Configuração recomendada (i7-11800H / GTX 1650 / 8 GB RAM)

Perfil de captura padrão Low, adaptativo Balanced, overlay até 2 Hz (degradado até 1 Hz), consumidor P3, RAM inicial estimada 50 MiB, RAM adicional desejada < 60 MB, teto de referência inicial 100 MiB, auto-start desativado, pressão crítica → liberação de recursos, Vision Manager desativado, homologação em Release. **Os 50 MiB continuam estimativa de engenharia, não medição.**

## Testes

Resultados reais medidos nesta VM (Linux, Bun), em 2026-12-10:

* **`bun x tsc --noEmit`: 0 erros.**
* **Frontend — vitest (suíte completa): 375/375 passaram (34 arquivos).** Incluídos os 7 testes novos da Fase 09.2 (§16): serviço (`requestAdmission`/`cancelAdmission`/`setResourceBudget`, `start` exige `admissionId`), store do overlay (fallback local, concessão insuficiente, concessão obsoleta, ENDED no encerramento) e 1 expectativa atualizada na store de captura (resposta antiga após reconexão → STALE).
* **Python — pytest: 98/98 passaram** (87 anteriores + 11 novos em `backend/tests/test_floating_overlay_consumer_state.py`).
* **`bun run desktop:frontend`: OK** (Vite build, 3,15 s).
* **Não executados aqui:** `cargo test`, `cargo check --locked`, testes de integração nativos — pendentes no Windows do Miguel, sem `cargo` nesta VM. Comandos para o Miguel:
  ```powershell
  cargo check --locked --manifest-path src-tauri/Cargo.toml
  bun run desktop:test:rust
  ```

---

## Verificação de Integridade (PowerShell)

**Pendente** — o build Release 0.9.2 ainda não foi executado. Comandos para o Miguel (PowerShell):

```powershell
Get-Item "Nexa AI Player_0.9.2_x64-setup.exe" | Select-Object Name, Length
Get-FileHash "Nexa AI Player_0.9.2_x64-setup.exe" -Algorithm SHA256
```

Tamanho e hash devem ser registrados aqui e no relatório — nenhum valor inventado.

## Medições

Ver `docs/relatorio-fase-09.md` (seção 23) e `docs/benchmark-fase-09-windows.json` (0.9.1, status `completed`, **registro preliminar com medição não isolada — preservado, sem alteração**). O novo arquivo `docs/benchmark-fase-09-2-windows.json` só existirá após uma execução real no Windows com o coletor corrigido. **Ordem:** primeiro `.\scripts\benchmark-fase-09.ps1 -Mode quick` (225 s), conferir FPS, identidade dos processos, frequência efetiva do overlay e contadores de sessão; só depois `-Mode full` (75 min). Metas ainda sem comprovação: inicialização do overlay abaixo de 1,5 s; geometria abaixo de 100 ms; regressão do FPS de captura inferior a 5%; RAM adicional < 60 MB; CPU adicional < 1 p.p.; estabilidade de 30 min; 10 ciclos individuais; 0 sessões abandonadas.

## Pendências conhecidas (não bloqueiam o uso)

* **Homologação em runtime da negociação (§7/§8)** — pendente no Windows do Miguel: confirmação da allowlist do bridge e do fluxo completo frontend → bridge → Python Resource Registry.
* **Testes Rust** — pendentes (`cargo test`, `cargo check --locked`), sem `cargo` nesta VM.
* **Benchmark quick e full** — pendentes no Windows (quick primeiro, depois full).
* **Build Release 0.9.2 + SHA-256** — pendentes.
* **Múltiplos monitores e DPI** — homologação pendente no Windows.
* **SHA-256 do instalador 0.8.5 a recalcular** sobre o instalador real (herdado da Fase 08.6).
* O checklist da §19 da especificação (43 requisitos) está em `docs/relatorio-fase-09.md`, seção 23.11: 33 concluídos, 1 parcial, 9 pendentes (todos dependentes de Windows, execução ou decisão do Miguel).

## Validação no Windows

Pendente — aguardando o Miguel. Ordem sugerida:

1. `cargo check --locked --manifest-path src-tauri/Cargo.toml`
2. `bun run desktop:test:rust`
3. `bun run desktop:build` (Release 0.9.2) + registro do SHA-256
4. `.\scripts\benchmark-fase-09.ps1 -Mode quick` (225 s) — validar o coletor
5. `.\scripts\benchmark-fase-09.ps1 -Mode full` (75 min) — homologação
6. Homologação multi-monitor/DPI
