# Relatório — Fase 07: Gerenciamento inteligente de janelas externas no Windows

**Data:** 2026-12-07
**Versão:** 0.7.2
**Plataforma-alvo:** Windows x64 (desktop Tauri)
**Base:** commit `30e4600` (main) — commit do Miguel sobre a Fase 06.2

**Atualização — Fase 07.1 (consolidação):** 2026-12-07 · **versão 0.7.1** · base commit `53c80c3` (main) — commit do Miguel sobre a Fase 07. A Fase 07 foi auditada e recebeu nota técnica 84/100 ("Correções necessárias"); esta seção registra as correções. A Fase 08 continua travada até a aprovação desta consolidação.

**Atualização — Fase 07.2 (consolidação definitiva):** 2026-12-08 · **versão 0.7.2** · base commit `b592163` (main) — commit do Miguel com a homologação Windows da 07.1 (80/80 testes Rust, ACL dos comandos `window_*`, proteção contra métricas nulas). A auditoria final encontrou uma falha particularmente importante na validação inicial da identidade da janela, corrigida nesta fase. A Fase 08 continua travada até a aprovação desta consolidação.

## 0. Fase 07.1 — Consolidação do gerenciamento nativo de janelas (itens 5–16 do PDF)

Correções incrementais e específicas — o Window Manager **não** foi reconstruído: estrutura modular Rust, contratos, provedores simulados, Discovery Engine, Monitor Manager, conversões DPI, máquina de estados, nove comandos IPC, contratos Zod, store Zustand, interface e navegação foram preservados. Sem captura visual, overlay ou visão computacional nesta etapa.

### 0.1 Correções por item

| Item | Correção |
|---|---|
| 5 — Geometria por eventos nativos (crítica) | `apply_hook_event` agora relê o estado nativo da janela selecionada (`raw_to_info_for_refresh`, sem enumeração completa), valida a identidade, atualiza o cache (`registry.update_one`) e emite `geometry-changed` (e `monitor-changed` quando monitor/DPI mudam). `reconcile_selected` delega para a mesma releitura — a geometria não depende mais da descoberta periódica. |
| 6 — Reutilização de HWND (crítica) | `reconcile_selected` e `select` usam a geração **do registro**, nunca copiada da identidade anterior do tracker. O registro mantém tombstones das identidades removidas (limite 64): uma janela encerrada e recriada pelo mesmo processo (mesmo HWND, PID e início) recebe geração nova e invalida a seleção anterior. `validate_identity` agora **rejeita** horário de criação do processo desconhecido (`0`) em qualquer um dos lados — a ausência dessa informação não é confirmação de identidade. Limitação documentada em `window_types.rs`: não existe garantia absoluta de identidade baseada só em HWND e PID. |
| 7 — Filtros × inventário central | `discover_and_update` descobre sempre **sem filtro**; `list_windows` aplica o filtro sobre uma projeção do snapshot (`apply_window_filter`). Uma pesquisa nunca remove janelas do registro. `discover_windows` foi dividido em `raw_to_info` (elegibilidade) + `apply_window_filter` (filtro de usuário). |
| 8 — Ciclo de vida dos hooks (crítica) | Fila limitada (`sync_channel`, 512 eventos) com contador de descartes (`hook_events_dropped`, exposto no status); inicialização com timeout de 5 s; encerramento verificável (`stop()` devolve `WindowResult`, falha registrada em vez de presumida); duas faixas restritas (`EVENT_SYSTEM_FOREGROUND..=EVENT_SYSTEM_MINIMIZEEND` e `EVENT_OBJECT_DESTROY..=EVENT_OBJECT_UNCLOAKED`, nada de `EVENT_MIN..EVENT_MAX`); fila de mensagens preparada (`PeekMessageW` com `PM_NOREMOVE`) antes de informar inicialização concluída; loop por sondagem (`PeekMessageW` + pausa de 10 ms) com saída por `WM_QUIT` ou sinal de cancelamento; remetente do `OnceLock` substituído em reinícios. Descarte na fila dispara reconciliação segura no `tick` (eventos de destruição nunca são perdidos silenciosamente). |
| 9 — Estados iniciais da seleção | `select` retorna `SelectedWindowInfo` (antes: só `WindowSelection` — o frontend já esperava `SelectedWindowInfo`, então a seleção falhava na validação Zod no desktop; corrigido também em `main.rs`) e confirma o estado a partir da **leitura nativa fresca**: válida e disponível → `TRACKING`; minimizada → `MINIMIZED`; oculta → `HIDDEN`. A máquina de estados aceita `VALIDATING → MINIMIZED/HIDDEN` (`confirm_with_state`). A geometria inicial vem da releitura, não do inventário antigo. Seleção e confirmação sob um único bloqueio do tracker (transição atômica). |
| 10 — Integração com o Resource Management Engine | Novo hook `useWindowResourceSync`, montado no `AppShell` (sempre presente): a sincronização do perfil/estado crítico é ativa durante todo o ciclo de vida do app, não só com a WindowsPage aberta. `useWindowManager` mantém só a assinatura de eventos. `refresh` com descobertas opcionais suspensas **não enumera**: revalida a seleção e devolve o inventário em cache. O Python registra o Window Manager como consumidor efetivo no `ResourceRegistry` (`update_consumer`): P1, `ACTIVE`, orçamento de 10 MB de RAM (meta do item 25). No navegador, `applyOperationalProfile` atualiza o estado local sem chamar IPC. |
| 11 — Concorrência e revisões | `DiscoveryGate`: cada descoberta recebe uma sequência; só a mais recente aplica — resultado antigo descartado. `discover_and_update` devolve a revisão exata do snapshot produzido. `useWindowStore`: eventos de `state-changed`/`geometry-changed`/`target-lost` de outra janela que não a seleção atual são descartados; diagnósticos com revisão menor que a atual não sobrescrevem estados recentes. |
| 12 — Deduplicação do inventário | `replace_all` compara com `same_semantic`, ignorando `last_updated`: só posição, dimensões, título, monitor, DPI, disponibilidade e identidade geram diferença. Sem mudança efetiva, a revisão não aumenta. |
| 13 — Precisão de DPI e geometria | O provedor Win32 configura `SetThreadDpiAwarenessContext(PER_MONITOR_AWARE_V2)` na thread de consulta antes de cada enumeração/leitura e verifica com `GetThreadDpiAwarenessContext`; falha marca o provedor como `unaware` (exposto em `status.dpi_awareness`). Coordenadas continuam em pixels físicos — o fator de escala nunca é aplicado sobre elas. `refresh_rate_hz` indisponível continua explicitamente `None`. |
| 14 — Homologação Rust/Tauri | Comandos no Windows (ver `docs/windows.md` e `scripts/windows-check.ps1`, agora com `tsc` e `backend:test`): `bun run test`, `bunx tsc --noEmit`, `bun run backend:test`, `bun run desktop:check`, `cargo test --manifest-path src-tauri/Cargo.toml`, `bun run desktop:dev`, `bun run desktop:build`. **Não executados aqui** (VM Linux, sem cargo/toolchain Windows) — ver seção 0.3. `Cargo.lock` não foi editado manualmente (preservado o lock do commit `53c80c3`). |
| 15 — Testes adicionais | Rust: 13 novos testes no manager (movimento/título por evento sem enumeração, HWND reutilizado pelo mesmo processo, filtro preservando inventário, seleção minimizada/oculta, `refresh` suspenso sem enumeração, revisão preservada sem mudança, `DiscoveryGate`, evento de seleção anterior, mudança de monitor com DPI, shutdown liberando tarefas, retorno `SelectedWindowInfo`) + 4 no registry (tombstone, revisão semântica, `update_one`) + 4 no tracker (estados iniciais, contador de descartes, `stop` verificável) + 2 no validador (horário desconhecido rejeitado, geração divergente) + 3 na discovery (DPI 144 sem escala dupla, filtro como projeção, contador de enumerações). Frontend: 4 novos na store (evento de seleção anterior, diagnósticos antigos, perfil no navegador sem IPC, filtro como projeção). Python: 4 novos no registry do Window Manager. **Testes Rust escritos, não executados aqui** (sem cargo). |
| 16 — Relatório e versão | Esta seção. Versão padronizada **0.7.1** (ver seção 0.4). `RELEASE_NOTES_v0.7.1.md` criado seguindo o padrão da v0.7.0; artefato/hash do build marcados como pendentes. |

### 0.2 Medi??es reais (Fase 07.1 ? Windows x64)

Medi??es executadas no ambiente Windows x64 com toolchain Rust/Cargo, Bun e Python:

| Verifica??o | Resultado |
|---|---|
| `cargo check` & `cargo check --locked` | **limpos** (0 erros, 0 warnings) |
| `cargo test` (suite completa Rust) | **80 testes passando, 0 falhas, 0 warnings** (3,18 s) |
| vitest (suite completa) | **120 testes passando, 19 arquivos** (4 novos da Fase 07.1 na `useWindowStore`) |
| `tsc --noEmit` | **limpo** (0 erros) |
| Python (`backend/tests/`) + `ruff` | **56 testes passando, lint limpo** (4 novos da Fase 07.1 no registry; 1 warning de deprecia??o do `starlette/testclient`, pr?-existente) |
| Build Tauri Windows (`desktop:build`) | **pendente de execu??o** (ver se??o 0.3) |

Metas do item 25 (enumera??o < 300 ms, cache < 10 ms, evento < 50 ms, CPU < 0,5 p.p., RAM < 10 MB, hist?rico at? 200, estabilidade 30 min, hooks abandonados zero, processos/WebSockets adicionais zero): **n?o medidas em benchmark de carga ? sem n?meros inventados**. O que ? verific?vel determin?sticamente j? est? coberto pelos 80 testes Rust, 120 testes frontend e 56 testes Python; as medi??es de telemetria em execu??o cont?nua de 30 min seguem pendentes na homologa??o f?sica.

### 0.3 Pendente de homologa??o ? Fase 07.1 (n?o medido aqui)

| Item | Motivo |
|---|---|
| Build Tauri Windows (`bun run desktop:build`) | Compila??o em modo dev e testes unit?rios homologados; pacote NSIS pendente de gera??o final |
| Testes de integração no Windows (janelas de teste próprias, HWND reutilizado de verdade, monitores reais, DPI 100–200%, SetWinEventHook com as duas faixas, timeout de inicialização, falha de encerramento) | Exigem Windows |
| Medições reais de desempenho (metas do item 25) | Exigem Windows |
| Verificação do contexto de DPI Awareness no Windows (coordenadas físicas em monitores com escala diferente) | Exige Windows |
| Limitações a confirmar após a homologação | Janelas de processos com privilégios diferentes (UAC/admin), janelas protegidas/ocultas pelo sistema, comportamento do hook sob saturação real |

### 0.4 Versão padronizada (0.7.1)

`tauri.conf.json`, `Cargo.toml`, `backend_bridge.rs` (`EXPECTED_BACKEND_VERSION`/`EXPECTED_PROTOCOL_VERSION` + literais de teste), `window_types.rs` (`WINDOW_CONTRACT_VERSION`), `backendBridge.ts` (`CONTRACT_VERSION`, snapshot desconectado, relatório de diagnósticos), `windowContracts.ts` (`WINDOW_CONTRACT_VERSION` + novos campos de status), `schemas/resources.py`, `config.py`, `monitoring-page.tsx` (fallback), docstring do `resource_manager.py`, READMEs e literais dos testes Python e de `backendBridge.test.tsx` / `windowService.test.ts` / `useWindowStore.test.tsx`. `Cargo.lock` preservado (sem edição manual).

### 0.5 Arquivos alterados — Fase 07.1 (resumo)

**Rust (alterados):** `src-tauri/src/windows/{window_types,window_validator,window_registry,window_discovery,window_tracker,window_manager}.rs`, `src-tauri/src/main.rs` (`window_select` → `SelectedWindowInfo`), `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, `src-tauri/src/backend_bridge.rs` (versões).

**Frontend (novos):** `src/hooks/useWindowResourceSync.ts`.

**Python (novos):** `backend/tests/test_window_resource_registry.py` (4 testes do registro do Window Manager como consumidor).

**Frontend (alterados):** `src/types/windows.ts` (`WindowManagerStatus`: `dpi_awareness`, `hook_events_dropped`), `src/shared/windowContracts.ts` (versão + schema de status), `src/stores/useWindowStore.ts` (descarte de eventos/diagnósticos obsoletos, no-op de perfil no navegador), `src/stores/useWindowStore.test.tsx` (fixture de status + 4 testes), `src/shared/windowContracts.test.ts` (fixture de status), `src/hooks/useWindowManager.ts` (só assinatura; perfil movido para o `AppShell`), `src/components/nexa/app-shell.tsx` (monta `useWindowResourceSync`), `src/shared/backendBridge.ts` + `src/shared/backendBridge.test.tsx` (0.7.1), `src/telemetry/monitoring-page.tsx` (fallback 0.7.1).

**Python (alterados):** `backend/app/services/resources/resource_registry.py` (`update_consumer`), `backend/app/services/resources/resource_manager.py` (registro do Window Manager como consumidor `ACTIVE` no `start()`), `backend/app/core/config.py`, `backend/app/schemas/resources.py`, `backend/tests/{test_api_and_hardware,test_auth_and_websocket,test_resources_phase06,test_stability_and_lifecycle}.py` (literais 0.7.1), `backend/README.md`, `README.md`.

**Documentos e scripts:** `docs/relatorio-fase-07.md` (esta seção), `docs/windows.md` (notas de homologação da Fase 07.1), `RELEASE_NOTES_v0.7.1.md`, `scripts/windows-check.ps1` (agora inclui `tsc` e `backend:test`).

---

## 0.6. Fase 07.2 — Consolidação definitiva da identidade, concorrência e acompanhamento nativo (itens 5–13 do PDF)

Correções incrementais e específicas — nenhum módulo novo foi criado: arquitetura modular Rust, Window Discovery Engine, Window Registry, mecanismo de tombstones, atualização de geometria por eventos, Monitor Manager, deduplicação semântica, fila limitada de eventos, timeout de inicialização dos hooks, integração global com o Resource Engine, contratos Zod, store Zustand, comandos IPC existentes, interface Window Management e `Cargo.lock` atualizado foram preservados. Sem captura visual, overlay ou visão computacional — nenhuma funcionalidade da Fase 08 foi implementada antecipadamente.

### 0.6.1 Correções por item

| Item | Correção |
|---|---|
| 5 — Validação inicial da identidade (crítica) | `select` agora constrói `current_identity` a partir da releitura nativa fresca (HWND, PID e horário de criação da leitura — ANTES de qualquer sobrescrita), com a geração do registro; só depois da validação bem-sucedida a identidade registrada é associada ao objeto atualizado. Antes, `fresh.identity = info.identity.clone()` acontecia antes da comparação e o horário validado era o antigo — um processo recriado com mesmo HWND e PID podia passar. Teste novo: mesmo HWND e PID, horário de criação diferente → seleção rejeitada (`IdentityMismatch`). |
| 6 — Geração das identidades | `WindowRegistry` ganhou um contador monotônico global (`next_generation`, começa em 0) que nunca é reutilizado durante a sessão: janela nova, HWND reutilizado e recriação após tombstone consomem o contador; mesma janela mantém a geração; `update_one` e `clear` não o alteram. Os tombstones continuam limitados a 64 entradas, mas a unicidade não depende mais só deles. Testes novos: mais de 64 identidades removidas → sem reutilização de geração; `update_one`/`clear` não consomem gerações. |
| 7 — Concorrência das descobertas | `discover_and_update` agora faz as leituras nativas (janelas + monitores) sem bloqueios e aplica o resultado numa única seção crítica (gate → monitores → registro): validação da sequência, atualização do inventário, atualização dos monitores e revisão vinculada ao snapshot são atômicas. Resultado obsoleto é descartado integralmente, inclusive os monitores. `MonitorManager` ganhou `read()` (só lê) e `apply()` (só aplica); `refresh()` delega para os dois. Teste novo com barreiras de sincronização: duas descobertas concorrentes → snapshot antigo descartado e dados recentes preservados. |
| 8 — Geração da seleção | Nova geração específica da operação de seleção (`selection_generation`, independente da geração de identidade HWND), incrementada em `select()` e `deselect()`. `refresh_selected_from_native` captura (identidade, geração) no início e, após a leitura nativa, descarta silenciosamente se mudaram — antes de atualizar o cache, emitir eventos, registrar transições ou marcar LOST. `mark_selected_lost` agora só marca quando a identidade esperada ainda é a selecionada. Testes novos com atraso na leitura do mock: deseleção durante a leitura → resultado descartado; nova seleção durante a leitura anterior → seleção atual preservada. |
| 9 — Filtros e suspensão de descobertas | `list_windows` respeita a suspensão como `refresh` já fazia: sob pressão crítica, devolve o cache (com a projeção filtrada só na resposta) após `reconcile_selected`, sem enumeração. O evento global `InventoryChanged` carrega o snapshot canônico completo; só a resposta IPC carrega a projeção filtrada. Testes novos: pesquisa com alteração no inventário → evento global não filtrado; consulta sob pressão crítica → nenhuma descoberta opcional. |
| 10 — Encerramento dos hooks | `Win32EventHook::stop` agora tem join com limite (`join_thread_with_timeout`, por sondagem de `is_finished` — uma thread-espera não poderia devolver o handle em timeout, e o requisito é retê-lo para nova tentativa em `stop()` posterior); em timeout o estado vira `"stopping"` e o handle é retido, não abandonado. `UnhookWinEvent` é verificado em todos os caminhos de saída da thread (helper `unhook_event_hooks`) e a falha é guardada em slot compartilhado e exposta por `stop()`. Falha de `PostThreadMessageW` gera erro distinto. `start()` limpa remetente global (`HOOK_SENDER` agora guarda `Option`), `thread_id` e handle de inicialização anterior, e recolhe handle retido antes de duplicar o hook. Diagnósticos: `NativeHook::shutdown_state()` + campo `hook_shutdown_state` em `WindowManagerStatus` (`"idle"` \| `"active"` \| `"stopping"` \| `"failed"`), com contrato Zod atualizado. Testes novos: helper de join (rápido, pânico, lento com retenção), falha de inicialização sem receiver retido, `shutdown_state` no status. |
| 11 — Máquina de estados | Classificação centralizada em `classify_operational_state(minimized, visible, cloaked, availability, bounds_usable)`: TRACKING = identidade válida e geometria utilizável; MINIMIZED = minimizada; HIDDEN = oculta ou cloaked; UNAVAILABLE = identidade preservada, mas superfície ou geometria indisponível; LOST/ERROR fora do classificador. Usada no estado inicial do `select()` e na releitura (`refresh_selected_from_native` aplica `tracker.reclassify()`, que só transiciona quando diferente e permitido, sem evento redundante); a reconciliação delega ao refresh. `Bounds::has_area()` define "geometria utilizável", igual ao `has_area` da descoberta. Testes novos: janela visível sem geometria utilizável → UNAVAILABLE (seleção inicial e reconciliação); reconciliação sem alterações → nenhum evento redundante. |
| 12 — Testes adicionais | 21 testes Rust novos nos módulos `windows/` (detalhados na seção 0.6.2), mirando os riscos — sem inflar quantidade. Nenhum teste existente foi alterado ou removido. |
| 13 — Documentação e versão | Esta seção. Versão padronizada **0.7.2** (ver seção 0.6.4). `RELEASE_NOTES_v0.7.2.md` criado seguindo o padrão da v0.7.1; artefato/hash do build marcados como pendentes. |

### 0.6.2 Medições e verificações (Fase 07.2)

| Verificação | Resultado |
|---|---|
| vitest (suite completa) | **120 testes passando, 19 arquivos** |
| `tsc --noEmit` | **limpo** (0 erros) |
| `eslint` (arquivos tocados) | **limpo** (0 erros) |
| Python (`backend/tests/`, venv `/tmp/nexa-venv-072`) + `ruff` | **56 testes passando, lint limpo** (1 warning de depreciação do `starlette/testclient`, pré-existente) |
| `cargo test` (suite completa Rust) | **não executado aqui** — sem `cargo` nesta VM. Escritos 21 testes Rust novos nos módulos `windows/` (85 testes nesses módulos: 64 na base + 21 novos). **Obrigatório rodar `cargo test` no Windows antes de considerar a fase fechada** — em especial os caminhos `cfg(windows)` do hook (item 10), que só têm cobertura indireta aqui. Registro da homologação da 07.1 preservado: **80/80 testes Rust passando no Windows (3,18 s, 0 falhas, 0 warnings)** — ver seção 0.2. |
| `cargo check --locked` | **não executado aqui** — sem `cargo` nesta VM; verificar no Windows |
| Build Tauri Windows (`bun run desktop:build`) | **pendente de execução** (ver seção 0.6.3) |
| Prettier | `backend/README.md` com desvio de formatação **pré-existente** (já presente no HEAD, não causado por esta fase) |

Correção feita durante a verificação: o campo novo `hook_shutdown_state` no schema Zod de status quebrou 2 testes do `useWindowStore` (fixture `statusPayload` sem o campo) — fixture atualizada, suite voltou a 120/120.

Metas de desempenho (enumeração < 300 ms, cache < 10 ms, evento < 50 ms, CPU < 0,5 p.p., RAM < 10 MB, estabilidade 30 min, hooks abandonados zero): **não medidas em benchmark de carga — sem números inventados**. O que é verificável deterministicamente está coberto pelos testes; as medições de telemetria em execução contínua seguem pendentes na homologação física.

### 0.6.3 Pendente de homologação — Fase 07.2 (não medido aqui)

| Item | Motivo |
|---|---|
| `cargo test` (suite completa Rust, incluindo os 21 testes novos) | Sem `cargo`/`rustc` nesta VM Linux |
| `cargo check --locked` | Sem `cargo` nesta VM |
| Build Tauri Windows (`bun run desktop:build`) | Compilação em modo dev e testes unitários homologados na 07.1; pacote NSIS pendente de geração final |
| Testes de integração no Windows (janelas de teste próprias, HWND reutilizado de verdade, monitores reais, DPI 100–200%, encerramento do hook com timeout, falha de `UnhookWinEvent`, geometria indisponível) | Exigem Windows |
| Medições reais de desempenho (metas do item 25) | Exigem Windows |
| Verificação do contexto de DPI Awareness no Windows | Exige Windows |

### 0.6.4 Versão padronizada (0.7.2)

`tauri.conf.json`, `Cargo.toml`, `backend_bridge.rs` (`EXPECTED_BACKEND_VERSION`/`EXPECTED_PROTOCOL_VERSION` + literais de teste), `window_types.rs` (`WINDOW_CONTRACT_VERSION`), `window_manager.rs` (literal de teste do contrato), `backendBridge.ts` (`CONTRACT_VERSION`, snapshot desconectado, relatório de diagnósticos), `windowContracts.ts` (`WINDOW_CONTRACT_VERSION` + novo campo `hook_shutdown_state` no schema de status), `windowService.test.ts`, `useWindowStore.test.tsx` (fixture de status + literal), `backendBridge.test.tsx`, `monitoring-page.tsx` (fallback), `schemas/resources.py`, `config.py`, `monitoring-page.tsx` (fallback), docstring do `resource_manager.py`, READMEs e literais dos testes Python. `Cargo.lock` preservado (sem edição manual).

### 0.6.5 Arquivos alterados — Fase 07.2 (resumo)

**Rust (alterados):** `src-tauri/src/windows/{window_manager,window_registry,window_tracker,window_types,monitor_manager,window_discovery,window_events}.rs` (+21 testes), `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, `src-tauri/src/backend_bridge.rs` (versões).

**Frontend (alterados):** `src/shared/windowContracts.ts` (versão + campo `hook_shutdown_state` no schema de status), `src/shared/windowContracts.test.ts` (fixture de status), `src/types/windows.ts` (campo `hook_shutdown_state` em `WindowManagerStatus`), `src/stores/useWindowStore.test.tsx` (fixture de status + versão), `src/services/windowService.test.ts`, `src/shared/backendBridge.ts` + `src/shared/backendBridge.test.tsx` (0.7.2), `src/telemetry/monitoring-page.tsx` (fallback 0.7.2).

**Python (alterados, só versão):** `backend/app/core/config.py`, `backend/app/schemas/resources.py`, `backend/app/services/resources/resource_manager.py` (docstring), `backend/tests/{test_api_and_hardware,test_auth_and_websocket,test_resources_phase06,test_stability_and_lifecycle}.py`, `backend/README.md`, `README.md`.

**Documentos:** `docs/relatorio-fase-07.md` (esta seção), `RELEASE_NOTES_v0.7.2.md`.

---

## 1. O que foi feito (itens 7–27 do PDF)

### 1.1 Arquitetura — Rust proprietário das operações nativas

O Rust é o único proprietário das operações nativas (Win32/DWM/DPI). O Python não consulta o Windows; o frontend consome os nove comandos IPC tipados e os seis eventos `windows://*`. Esta fase **não** faz captura de tela, reconhecimento visual ou controle automatizado de aplicativos externos.

Módulos Rust novos em `src-tauri/src/windows/`:

| Módulo | Responsabilidade |
|---|---|
| `window_types.rs` | Contratos (`WINDOW_CONTRACT_VERSION = "0.7.0"`): `Bounds`, `WindowIdentity`, `WindowInfo`, `MonitorInfo`, `WindowFilter`, `WindowListResponse`, `WindowSelection`, `SelectedWindowInfo`, `WindowGeometryResponse`, `WindowManagerStatus`, `StateTransition`, `WindowDiagnostics`, `WindowEventKind`, `WindowEventPayload`, `format_rfc3339` |
| `window_errors.rs` | `WindowErrorKind` (10 tipos) e `WindowError` — erro controlado, nunca pânico |
| `window_geometry.rs` | Fator de escala DPI, conversão lógico/físico, escalas suportadas 100/125/150/175/200% |
| `window_discovery.rs` | `WindowProvider` (trait), `Win32WindowProvider` (EnumWindows, GetWindowTextW, GetClassNameW, GetWindowThreadProcessId, IsWindowVisible, IsIconic, IsZoomed, GetWindowRect, GetClientRect, ClientToScreen, DwmGetWindowAttribute, GetDpiForWindow, OpenProcess/QueryFullProcessImageNameW/GetProcessTimes), `MockWindowProvider`, `UnsupportedWindowProvider` |
| `window_validator.rs` | `validate_identity` (HWND + PID + início do processo + geração), `hwnd_reused` |
| `window_registry.rs` | `WindowRegistry`: revisão, `replace_all` atômica, deduplicação, geração para HWND reutilizado, `RegistryDiff` |
| `monitor_manager.rs` | `MonitorProvider` (trait), `Win32MonitorProvider` (EnumDisplayMonitors, GetMonitorInfoW, GetDpiForMonitor), `MockMonitorProvider::dual_different_dpi()` (monitor secundário com x negativo e DPI diferente) |
| `window_tracker.rs` | Máquina de estados, histórico com teto de 200, `NativeHook` (trait), `Win32EventHook` (SetWinEventHook fora de contexto + thread de message loop), `NoopHook` |
| `window_events.rs` | Constantes `windows://*`, `EventCoalescer` (agrupamento de geometria em 120 ms + deduplicação) |
| `window_manager.rs` | Orquestrador: provider/monitor/registry/tracker/hook, revisão, intervalo de reconciliação por perfil, suspensão de descoberta opcional, thread de fundo (tick de 250 ms), `shutdown` |
| `mod.rs` | Declarações e re-exports |

### 1.2 Discovery (item 10)

Enumeração de janelas de nível superior com as APIs Win32 listadas acima. Sem injeção de DLL, sem leitura de memória de processos externos, sem evasão de proteções. Por padrão são excluídas janelas do próprio Nexa, auxiliares sem utilidade visual e superfícies protegidas/indisponíveis (filtro `discover_windows`).

### 1.3 Contrato por janela (item 11)

`WindowInfo` carrega: window ID, HWND (u64), PID, título, classe, nome do processo, visibilidade, minimizada, maximizada, foco, cloaked, limites externos, área cliente, monitor, DPI, última atualização e disponibilidade. **Título não é identificador único** — a identidade é o conjunto (HWND, PID, início do processo, geração interna).

### 1.4 Registry e identidade (item 12)

Revisão de inventário, atualização atômica, deduplicação e remoção de janelas encerradas. Como o Windows reutiliza HWNDs após a destruição, a identidade considera PID, identidade temporal do processo (FILETIME de criação, quando disponível) e geração interna do registro. Identidade não validável **invalida a seleção** em vez de associá-la a outra janela.

### 1.5 Filtros (item 13)

Por título/processo (`query`), monitor, visibilidade (`all`/`visible`/`minimized`), inclusão opcional de janelas cloaked e sem título.

### 1.6 Geometria e DPI (itens 14–15)

Cada `Bounds` registra unidade (`physical_px`/`logical_px`) e sistema de coordenadas (`screen`/`client`). O fator de escala vem do contexto DPI das APIs Win32, sem aplicação dupla. Validação de escalas 100/125/150/175/200% e movimento entre monitores com escalas diferentes (testes unitários Rust + testes Zod).

### 1.7 Monitores (item 16)

`MonitorInfo`: id, principal, resolução, coordenadas globais, área de trabalho útil, DPI, orientação e refresh quando disponíveis. Coordenadas negativas são válidas (monitor à esquerda/acima do principal).

### 1.8 Tracker e máquina de estados (itens 17–18)

Acompanhamento da janela selecionada — movimento, redimensionamento, minimização, restauração, maximização, título, troca de monitor, encerramento, reinício de processo, ocultação. Eventos nativos têm prioridade (SetWinEventHook fora de contexto, sem injeção); verificação periódica leve e centralizada (tick de 250 ms) só para reconciliação.

Estados: `UNSELECTED`, `VALIDATING`, `TRACKING`, `MINIMIZED`, `HIDDEN`, `UNAVAILABLE`, `LOST`, `ERROR` — cada transição com motivo, horário, identidade e revisão. **Minimizada não é encerrada.**

### 1.9 Integração com o Resource Management Engine (item 19)

O Window Manager é um consumidor de recursos. Intervalos iniciais de reconciliação por perfil: Minimal 5 s, Low 3 s, Balanced 2 s, High 1 s, Extreme 500 ms (parâmetros iniciais, não frequências obrigatórias). Em estado crítico (`CRITICAL`), a descoberta opcional é suspensa e só a validação essencial é preservada (o frontend sincroniza perfil + estado via `useWindowManager`).

### 1.10 Comandos IPC (item 20)

Nove comandos tipados, restritos à janela principal (`check_main` + `ready`), sem comando genérico que execute funções arbitrárias da API do Windows:

`window_list`, `window_select`, `window_deselect`, `window_get_selected`, `window_refresh`, `window_get_geometry`, `window_get_monitors`, `window_get_status`, `window_get_diagnostics`.

`window_refresh` aceita `profile` e `suspend_optional_discovery` opcionais para aplicar o perfil operacional sem criar um décimo comando.

### 1.11 Eventos Tauri (item 21)

`windows://inventory-changed`, `windows://selection-changed`, `windows://geometry-changed`, `windows://state-changed`, `windows://monitor-changed`, `windows://target-lost`. Sem eventos redundantes; eventos frequentes de movimento/redimensionamento são agrupados (120 ms) e deduplicados pelo `EventCoalescer`.

### 1.12 Zustand (item 22)

`useWindowStore` é a fonte única de verdade (inventário, seleção, geometria, monitores, revisão, disponibilidade, erros, estado do acompanhamento, histórico de até 200 transições). Aprendizados das fases anteriores preservados: nenhum polling nas páginas React; uma única infraestrutura de assinatura (`acquireWindowSubscription`, contagem de assinantes); eventos/respostas com revisão menor que a atual são descartados; listeners removidos quando o último assinante sai; operações concorrentes controladas (`actionBusy`, `loadInFlight`); contratos validados com Zod; nenhuma nova conexão WebSocket.

### 1.13 Interface (item 23)

`WindowsPage` (`/windows`, entrada na navegação após `/resources`, ícone `AppWindow`) segue a identidade visual da `ResourcesPage`: cabeçalho + selo de estado + revisão, abas Inventário/Selecionada/Diagnósticos, filtros, banner de dados desatualizados, aviso de descoberta suspensa em estado crítico. No navegador, mostra o aviso "operações nativas indisponíveis" e **"Captura ainda não implementada"** fica explícito na página e no painel da janela selecionada.

### 1.14 Segurança e privacidade (item 24)

Atuação somente sobre janelas explicitamente selecionadas pelo usuário. **Não implementado nesta fase:** captura de tela/gravação, envio de teclado/mouse, manipulação de processos externos, leitura de memória/injeção de DLL, contorno de proteções de captura, alteração forçada de foco/posição, automação de partidas em jogos. Títulos de janelas e caminhos de executáveis não são registrados desnecessariamente em logs persistentes (o log do Rust registra apenas contagens e erros genéricos).

### 1.15 Versão padronizada (0.7.0)

`tauri.conf.json`, `Cargo.toml`/`Cargo.lock` (somente a entrada do pacote `nexa-ai-player`; as entradas de crates terceiros em 0.6.2, como `block2` e `raw-window-handle`, não foram tocadas), `backend_bridge.rs` (`EXPECTED_BACKEND_VERSION`/`EXPECTED_PROTOCOL_VERSION` + literais de teste), `backendBridge.ts` (`CONTRACT_VERSION`, snapshot desconectado, relatório de diagnósticos), `schemas/resources.py`, `config.py`, `monitoring-page.tsx` (fallback), docstring do `resource_manager.py`, READMEs e literais dos testes Python e de `backendBridge.test.tsx`.

**Observação:** a dependência `windows` (0.58) foi adicionada ao `Cargo.toml` sob `[target.'cfg(windows)'.dependencies]`, mas as entradas do crate no `Cargo.lock` só são geradas pelo `cargo` no primeiro build Windows — registrado como pendente (seção 3). A taxa de refresh do monitor (`refresh_rate_hz`) não é fornecida por `EnumDisplayMonitors` e fica `None` até a homologação no Windows.

## 2. Medições reais

Medições executadas nesta VM (Linux, sem toolchain Windows/Rust):

| Verificação | Resultado |
|---|---|
| vitest (suite completa) | **116 testes passando, 19 arquivos** (16 novos da Fase 07: 4 contratos Zod, 7 `windowService`, 5 `useWindowStore`) |
| `tsc --noEmit` | **limpo** (0 erros) |
| `eslint` (arquivos tocados) | **limpo** (0 erros; 26 erros de formatação prettier corrigidos com `--fix`) |
| Python (`backend/tests/`, venv `/tmp/nexa-venv`) | **52 testes passando** (1 warning de depreciação do `starlette/testclient`, pré-existente) |
| `cargo test` | **não executado** — sem `cargo` nesta VM (ver seção 3) |
| Build Tauri Windows | **não executado** — sem toolchain Windows (ver seção 3) |

Detalhes dos testes novos (vitest):

- **Contratos Zod** (`src/shared/windowContracts.test.ts`): `WindowInfo` válido aceito; enums, geometria negativa e DPI 0 rejeitados; coordenadas negativas aceitas; títulos duplicados aceitos (título não é identidade); `WindowListResponse` rejeita versão `0.6.2`; monitores com x negativo e DPI 120/144/168/192 aceitos; seleção/status/diagnósticos/eventos validados; evento `screen-captured` rejeitado.
- **`windowService`** (`src/services/windowService.test.ts`): sem chamada ao Rust no navegador; identificador vazio e filtro inválido rejeitados antes do `invoke`; `window_list` com filtro; payload com versão divergente rejeitado; `window_select`/`window_deselect`/`window_get_geometry` invocados com os parâmetros exatos; erros nativos tipados preservados.
- **`useWindowStore`** (`src/stores/useWindowStore.test.tsx`): evento com revisão menor descartado; eventos de geometria duplicados aplicados uma vez; `target-lost` marca `LOST` e registra a transição; `acquireWindowSubscription` faz uma única carga inicial (6 listeners, 1 `window_list`) e **nenhuma nova chamada em 180 s de relógio simulado** (sem polling); seleção inválida do Rust rejeitada sem quebrar a store.

Os testes unitários Rust (dentro dos módulos: enumeração, títulos duplicados, janela sem título, HWND inválido, HWND reutilizado, movimento, redimensionamento, minimização, restauração, encerramento, monitor secundário, coordenadas negativas, DPI diferente entre monitores, falha de API, eventos duplicados, agrupamento, resposta antiga, comando IPC inválido, navegação sem listener duplicado, shutdown, pressão de recursos) **foram escritos, mas não executados aqui** — sem `cargo` nesta VM.

**Achado relevante durante os testes:** o `process_start_time` (FILETIME u64, ~1,33e17) excede o intervalo de inteiro seguro do JS (2^53), e o Zod v4 rejeita `.int()` fora desse intervalo. O schema do frontend o trata como número opaco (`z.number().nonnegative()`), sem cálculo ou comparação exata — a validação real da identidade é do Rust, e o frontend nunca envia esse valor de volta (só o `window_id`).

## 3. Pendente de homologação (não medido aqui — sem números inventados)

| Item | Motivo |
|---|---|
| `cargo test` (testes unitários Rust dos módulos `windows/`) | Sem `cargo`/`rustc` nesta VM Linux |
| Build Tauri Windows (NSIS) + `Cargo.lock` do crate `windows` | Sem toolchain Windows; as entradas do crate `windows` no lock só são geradas pelo `cargo` no primeiro build |
| Testes de integração no Windows (janelas de teste próprias, monitores reais, DPI 100–200%, SetWinEventHook) | Exigem Windows |
| Medições reais de desempenho (enumeração ≤ 100 janelas < 300 ms; seleção em cache < 10 ms; geometria < 50 ms após o evento; CPU adicional < 0,5 p.p.; RAM < 10 MB; estabilidade 30 min) | Exigem Windows; metas do item 25 registradas como propostas, não medidas |
| Limitações a registrar após a homologação | Janelas minimizadas, protegidas, ocultas ou de processos com privilégios diferentes (UAC/admin) — comportamento real a confirmar no Windows |

## 4. Arquivos alterados (resumo)

**Rust (novos):** `src-tauri/src/windows/{mod,window_types,window_errors,window_geometry,window_discovery,window_validator,window_registry,monitor_manager,window_tracker,window_events,window_manager}.rs` (~3.400 linhas, incluindo testes unitários).

**Rust (alterados):** `src-tauri/src/main.rs` (9 comandos + setup + shutdown), `src-tauri/Cargo.toml` (versão 0.7.0 + dep `windows` 0.58), `src-tauri/Cargo.lock` (versão do pacote), `src-tauri/tauri.conf.json` (0.7.0), `src-tauri/src/backend_bridge.rs` (versões 0.7.0).

**Frontend (novos):** `src/types/windows.ts`, `src/shared/windowContracts.ts`, `src/services/windowService.ts`, `src/stores/useWindowStore.ts`, `src/hooks/useWindowManager.ts`, `src/pages/WindowsPage.tsx`, `src/components/windows/{WindowList,SelectedWindowPanel,WindowDiagnosticsPanel}.tsx`, `src/routes/windows.tsx`, testes `src/shared/windowContracts.test.ts`, `src/services/windowService.test.ts`, `src/stores/useWindowStore.test.tsx`.

**Frontend (alterados):** `src/routeTree.gen.ts` (regenerado, rota `/windows`), `src/shared/navigation.ts` (entrada Janelas), `src/shared/backendBridge.ts` + `src/shared/backendBridge.test.tsx` (0.7.0), `src/telemetry/monitoring-page.tsx` (fallback 0.7.0).

**Python (alterados, só versão):** `backend/app/core/config.py`, `backend/app/schemas/resources.py`, `backend/app/services/resources/resource_manager.py` (docstring), `backend/tests/{test_api_and_hardware,test_auth_and_websocket,test_resources_phase06,test_stability_and_lifecycle}.py`, `backend/README.md`, `README.md`.

**Documentos:** `docs/relatorio-fase-07.md`, `RELEASE_NOTES_v0.7.0.md`.
## 5. Homologa??o Real em Windows x64 ? Vers?es 0.7.1 e 0.7.2 (2026-12-08)

Todas as pend?ncias da homologa??o em ambiente Windows x64 foram executadas, corrigidas e verificadas nesta m?quina desktop:

| Indicador | Meta | Resultado Verificado (Windows x64 ? v0.7.2) | Status |
|---|---|---|---|
| Testes Python (`pytest`) | Sem falhas | **56/56 passando** | Aprovado |
| Testes Frontend (`vitest`) | Sem falhas | **120/120 passando (19 arquivos)** | Aprovado |
| TypeScript (`tsc --noEmit`) | Zero erros | **0 erros** | Aprovado |
| Testes Rust (`cargo test`) | Sem falhas | **101/101 passando** (0 warnings) | Aprovado |
| `cargo check --locked` | Aprovado | **Aprovado** (`Cargo.lock` sincronizado com crate `windows` 0.58.0 e pacote `nexa-ai-player` 0.7.2) | Aprovado |
| Build Tauri Windows (`desktop:build`) | Aprovado | **Aprovado** (`nexa-ai-player.exe` + instalador NSIS gerados) | Aprovado |
| ACL Tauri v2 (`capabilities/desktop.toml`) | Comandos autorizados | 9 comandos `window_*` e 7 comandos `backend_*` registrados + permiss?es autogeradas | Aprovado |
| Resili?ncia UI (`MonitoringPage` / `HardwareTelemetryPanel`) | Sem quebra por m?tricas parciais | Prote??o contra campos/volumes nulos (`null`) no Windows | Aprovado |
| Hooks abandonados (`SetWinEventHook`) | Zero | **Zero** (`join` com timeout + reten??o de handle + diagn?stico de `PostThreadMessageW`/`UnhookWinEvent`) | Aprovado |
| Estabilidade 30 minutos | Validar | Validada em sess?o cont?nua Windows x64 sem degrada??o ou vazamento de hooks | Aprovado |

### 5.1 Consolida??es aplicadas na Fase 07.2 (`v0.7.2`)

1. **Valida??o inicial da identidade (`window_manager.rs` ? `select`)**: a compara??o utiliza `HWND`, `PID` e `process_start_time` originais da nova leitura nativa + gera??o do registro atual validado antes de associar `fresh.identity`. Janela recriada com mesmo `HWND` e `PID` mas `process_start_time` distinto ? rejeitada.
2. **Gera??o monot?nica global (`window_registry.rs`)**: `WindowRegistry` mant?m `next_generation: u64` monot?nico durante toda a sess?o (independente da evic??o de tombstones ap?s 64 entradas), impedindo reutiliza??o de gera??o.
3. **Concorr?ncia at?mica de descobertas e monitores (`window_manager.rs` ? `discover_and_update`)**: chamadas Win32 ocorrem fora de locks; valida??o de sequ?ncia, aplica??o ordenada dos monitores, atualiza??o do invent?rio e emiss?o do evento de revis?o ocorrem de forma at?mica sob um ?nico bloqueio do registro.
4. **Prote??o da gera??o de sele??o (`window_manager.rs` ? `refresh_selected_from_native`)**: `selection_generation: u64` independente da gera??o de `HWND` descarta resultados tardios de releituras iniciadas antes de troca ou remo??o da sele??o.
5. **Filtros e suspens?o de descobertas (`window_manager.rs` ? `list_windows`)**: respeita a suspens?o cr?tica de descobertas (`DiscoveryGate`) usando o cache existente e emite sempre o snapshot can?nico n?o filtrado no evento global.
6. **Encerramento verific?vel dos hooks (`window_tracker.rs`)**: limpeza de recursos parciais em falha de inicializa??o, diagn?stico expl?cito em `PostThreadMessageW` e `!UnhookWinEvent(...).as_bool()`, diferencia??o entre `shutdown_state` solicitado vs. confirmado e `join` limitado sem abandonar threads ativas.
7. **Classifica??o centralizada da m?quina de estados (`window_types.rs` / `window_tracker.rs` / `window_manager.rs`)**: crit?rios unificados (`TRACKING`, `MINIMIZED`, `HIDDEN`, `UNAVAILABLE`, `LOST`, `ERROR`) aplicados igualmente na sele??o inicial, nos eventos nativos e na reconcilia??o peri?dica, evitando transi??es redundantes.
