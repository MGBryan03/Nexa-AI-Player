# Nexa AI Player — Release Notes v0.7.1

**Data:** 2026-12-07
**Plataforma:** Windows x64 (NSIS Setup)
**Artefato:** `Nexa AI Player_0.7.1_x64-setup.exe` — **pendente de build** (ver nota abaixo)
**SHA-256:** pendente de build (ver nota abaixo)

> **Nota:** o build Tauri (alvo Windows NSIS) não foi executado nesta etapa — o ambiente de implementação é Linux e não possui `cargo`/toolchain Rust nem alvo Windows. O artefato e o hash serão preenchidos após o build na máquina Windows. Nada aqui foi inventado: sem build, não há tamanho nem hash.

---

## Principais Melhorias e Correções

### 1. Consolidação do gerenciamento nativo de janelas (Fase 07.1)

Correções incrementais e específicas sobre a Fase 07 (auditoria: nota técnica 84/100, "Correções necessárias"). A Fase 08 continua travada até a aprovação desta consolidação.

* **Geometria por eventos nativos**: ao receber um evento da janela selecionada (movimento, redimensionamento, título, minimização, restauração, foco, mudança de monitor), o manager relê o estado nativo da janela, valida a identidade, atualiza o cache e emite os eventos correspondentes — sem enumeração completa. A reconciliação periódica usa a mesma releitura.
* **Reutilização de HWND**: a geração da identidade vem do registro, com tombstones das identidades removidas (limite 64). Uma janela encerrada e recriada pelo mesmo processo (mesmo HWND, PID e início) recebe geração nova e invalida a seleção anterior. Horário de criação do processo desconhecido **não** confirma identidade — a validação é rejeitada. Limitação documentada: não existe garantia absoluta de identidade baseada só em HWND e PID.
* **Filtros separados do inventário**: a descoberta é sempre sem filtro; o filtro atua sobre uma projeção do inventário central — uma pesquisa nunca remove janelas do registro.
* **Ciclo de vida dos hooks**: fila limitada (512 eventos) com contador de descartes (`hook_events_dropped`, exposto no status); inicialização com timeout de 5 s; encerramento verificável; duas faixas restritas de eventos (sistema: foreground + minimize; objeto: destroy/show/hide/location/name/cloaked); fila de mensagens preparada antes de informar inicialização concluída; descarte na fila dispara reconciliação segura.
* **Estados iniciais da seleção**: `window_select` agora devolve `SelectedWindowInfo` (antes só `WindowSelection` — o frontend já esperava o formato completo) e o estado inicial reflete a leitura nativa: válida e disponível → TRACKING; minimizada → MINIMIZED; oculta → HIDDEN.
* **Integração com o Resource Management Engine**: a sincronização do perfil operacional vive no `AppShell` (`useWindowResourceSync`) — ativa durante todo o ciclo de vida do app, não só com a página Windows aberta. `refresh` com descobertas opcionais suspensas não enumera: revalida a seleção e devolve o inventário em cache. O Window Manager é registrado como consumidor efetivo no Resource Registry (P1, `ACTIVE`, 10 MB de RAM).
* **Concorrência e revisões**: `DiscoveryGate` — só a descoberta mais recente aplica seu resultado. A revisão devolvida corresponde exatamente ao snapshot produzido. O frontend descarta eventos de seleção anterior e diagnósticos com revisão menor que a atual.
* **Deduplicação semântica**: `last_updated` sozinho não gera diferença nem aumenta a revisão.
* **DPI e geometria**: o provedor Win32 configura `PER_MONITOR_AWARE_V2` na thread de consulta e verifica o contexto; coordenadas continuam em pixels físicos, sem aplicação dupla do fator de escala. O status expõe `dpi_awareness`.

### 2. Segurança

* Atuação somente sobre janelas explicitamente selecionadas pelo usuário. Não implementado: captura de tela/gravação, envio de teclado/mouse, manipulação de processos externos, leitura de memória/injeção de DLL, contorno de proteções de captura, alteração forçada de foco/posição, automação de jogos. Títulos e caminhos de executáveis não são registrados desnecessariamente em logs persistentes.

### 3. Versão padronizada (0.7.1)

* Backend Python, Rust Bridge (`EXPECTED_BACKEND_VERSION` / `EXPECTED_PROTOCOL_VERSION`), `Cargo.toml`, `tauri.conf.json`, `backendBridge.ts`, `schemas/resources.py`, `config.py` e READMEs. `Cargo.lock` preservado (sem edição manual — o lock do commit `53c80c3` já estava atualizado via `cargo`).

### 4. Testes

* **Frontend — 120 testes passando (vitest)**: 4 novos da Fase 07.1 (`useWindowStore` — evento de seleção anterior descartado, diagnósticos antigos descartados, perfil no navegador sem IPC, filtro como projeção).
* **Python — 56 testes passando**: 4 novos da Fase 07.1 (registro do Window Manager como consumidor de recursos).
* **Rust — testes unitários escritos nos módulos `windows/`** (movimento/título por evento sem enumeração, HWND reutilizado pelo mesmo processo, filtro preservando inventário, seleção minimizada/oculta, `refresh` suspenso sem enumeração, revisão preservada sem mudança, `DiscoveryGate`, evento de seleção anterior, mudança de monitor com DPI, shutdown, tombstones, comparação semântica, `update_one`, horário desconhecido rejeitado, DPI 144 sem escala dupla) — **não executados aqui** (sem `cargo` nesta VM; rodar `cargo test` no Windows antes do release).

---

## Verificação de Integridade (PowerShell)

```powershell
# Preencher após o build Windows:
# (Get-FileHash "Nexa AI Player_0.7.1_x64-setup.exe" -Algorithm SHA256).Hash -eq "<SHA256>"
```

## Medições

Ver `docs/relatorio-fase-07.md` (seção 0, Fase 07.1) — o que foi feito por item do PDF, medições reais desta etapa (vitest, tsc, eslint, pytest) e itens marcados como pendentes de homologação nativa no Windows (cargo test, build Tauri, testes de integração e medições de desempenho).
