# Nexa AI Player — Release Notes v0.9.1

**Data:** 2026-12-09
**Plataforma:** Windows x64 (NSIS Setup)
**Artefato:** `Nexa AI Player_0.9.1_x64-setup.exe` — 3,92 MiB (4.108.313 bytes, build Release homologado no Windows em 10/12/2026)
**SHA-256:** `c4065321f1b9e3d9b6ffc19e6da298602e870b8d8df87d66abad37a07fa21d96`

> **Nota:** esta etapa é a entrega da **Fase 09.1 — Consolidação operacional, segurança e gerenciamento inteligente do overlay** (PDF da fase, v0.9.1, prioridade crítica, correções e integração, sem novos motores). Responde às correções obrigatórias da auditoria da Fase 09 (82/100, 09/12/2026): as divergências entre os provedores simulados e o comportamento de produção foram eliminadas no código — a política operacional agora é idêntica para ambos. Os testes de frontend, o TypeScript e o build do frontend desktop foram executados e aprovados nesta VM (seção "Testes"). O build Tauri Windows/NSIS, os testes Rust e a homologação física foram executados no Windows do Miguel em 10/12/2026 (seções "Validação no Windows" e "Auditoria da Fase 09.1"). Nada aqui foi inventado: os números de desempenho do benchmark são um registro preliminar, com as ressalvas da auditoria da Fase 09.1 (§5).

---

## O que mudou (Fase 09.1 — por seção da especificação)

### §8 — Política idêntica em produção e em testes (crítica)

- **Bypass da pressão crítica revertido:** as isenções `!is_live` em `apply_policy_locked` e em `show()` foram removidas — Critical/Error bloqueiam a exibição e aplicam a política para QUALQUER provedor. A decisão pendente da auditoria está respondida pela especificação §8: **o bypass foi revertido**.
- **Política aplicada durante o `start`:** pressão Critical/Error impede a criação da janela; a admissão pelo orçamento acontece antes da transição para Initializing.
- **DEGRADED mantém o modo solicitado (§8.1) — preservado:** frequência limitada, efeitos reduzidos (animações "none"). Isto não desabilita a política crítica: Critical/Error continuam bloqueando exibição, liberando a janela e suspendendo atualizações.

### §9 — Integração real do Resource Registry (crítica)

- **Admissão real:** `try_reserve()` recusa a criação quando a concessão conhecida é insuficiente (concedidos 40 MiB < estimados 50 MiB → `ResourceExhausted`). Concessão desconhecida usa o teto de referência de 100 MiB — a ausência nunca vira zero. Criação, suspensão, recuperação e destruição atualizam a reserva real do consumidor P3 `floating_overlay`.
- **Entrega da concessão — pendente (documentado em `main.rs`):** o lado Rust está pronto (`OverlayManager::set_granted_budget`), mas nenhum elo de produção o alimenta: o Python lista o consumidor como `overlay` (P2, `PLANNED_NOT_IMPLEMENTED`, concedido 0 MB) enquanto o Rust registra `floating_overlay` (P3); o frontend só encaminha a concessão de `visual_capture`. Falta o Python conceder orçamento ao consumidor do overlay e o frontend encaminhá-lo por um comando IPC próprio, com as garantias de identidade da Fase 08.4/08.5 — decisão de protocolo/IPC do Miguel, não inventada aqui.
- **Achado lateral (a confirmar em runtime):** a allowlist POST do bridge (`backend_bridge.rs:2257`) não inclui a rota que negocia a concessão da captura (`POST /api/v1/resources/consumers/visual_capture/state`) — pelo código, o POST seria rejeitado com `ENDPOINT_NOT_ALLOWED`. Se confirmado, o canal de negociação da captura já está silenciosamente degradado hoje, e o overlay herdaria o mesmo problema. A homologação da rota precisa entrar no trabalho de entrega da §9.

### §13 — Autorização e tipos de sessão (crítica)

- **`revalidate_session_source` corrigida:** a simulação do PDF (geração autorizada 7, snapshot 8, selecionada 8) agora **REJEITA** — a geração autorizada é a única válida. A identidade do processo (`process_start_time`) também é conferida.
- **`current_authorization_identity` revalida a origem** no momento da chamada (não retorna mais `authorized: true` só por existir sessão interna).
- **Dois tipos de sessão:** `Diagnostic` (nunca adota capturas posteriores) e `CaptureBound` (só com captura ativa da mesma janela, revalidada por id + geração + janela). O contrato próprio do overlay passa a **0.9.1**.

### §10/§11 — Acompanhamento da origem e DPI

- O tick compara **X/Y** da origem (uma janela movida sem redimensionar agora é percebida); a posição é relativa à **área cliente da origem**, limitada à área útil do monitor.
- **Sem geometria inventada:** o fallback 1920×1080 foi removido — sem monitor confiável, o `start` recusa a criação e a janela fica oculta até revalidação.
- **Um único sistema de coordenadas (físico):** margens e dimensões convertidas uma vez por monitor; a posição real é validada após aplicar (tolerância de 1 px) e corrigida quando diverge. A geometria do status é a real do manager — o 340×260 fabricado foi removido.

### §12 — Modos informativo/interativo

- **`set_focusable` real** e **click-through real** (`set_ignore_cursor_events`) no modo informativo; o interativo desativa o click-through e libera o foco. `always_on_top` condicionado à origem em primeiro plano. Sem interceptação/encaminhamento/simulação de entradas.

### §14 — Eventos de autorização em produção

- Os 6 eventos `windows://*` chegam ao `OverlayManager` (`register_overlay_window_event_listeners` em `main.rs`) — a detecção não depende só do tick de 50 ms. Revogação com prioridade; janela restaurada não reaparece sob pressão crítica/erro, pausa ou ocultação manual.

### §15 — Permissão específica da janela flutuante (alta)

- Nova permissão **`allow-overlay-readonly`**: só leitura de status, configuração, snapshot, identidade da sessão e diagnóstico do overlay + assinatura dos eventos próprios. O `overlay.json` não referencia mais `allow-desktop-services` (que liberava todos os comandos, incluindo iniciar captura e ativar visão).

### §16 — Custo real do scheduler

- Snapshot construído **só quando a emissão está prevista** (a 2 Hz, ~2 construções/s em vez de ~20); `hardware_metrics()` consulta o cache do Backend Bridge antes da coleta nativa, sem esperar 40 ms sob o bloqueio; dedup semântica (indicadores, não sequência/timestamp).

### §17 — Telemetria com proveniência independente

- Cada conjunto de métricas (hardware, captura, Resource Engine) tem proveniência, idade e disponibilidade independentes; `telemetry_available` deriva só do canal do backend — uma leitura local de RAM nunca comprova backend conectado.

### §18 — Sincronização de config entre janelas

- Os 8 eventos vão para a flutuante com a **configuração efetiva** (o adaptador nunca recebe `OverlayConfig::default()`); **revisão oficial preservada** (o frontend não incrementa revisão localmente); a flutuante respeita a efetiva; o **refresh repetitivo foi eliminado** (objeto do hook memoizado, `refreshAll` sem o `getConfig` descartado — 4 IPCs → 3 por refresh).

### §19 — Encerramento/destruição

- `destroy` não descarta o handle antes de confirmar o sucesso (falha → estado Error, referência preservada, nova tentativa); erros de janela registrados (não ignorados silenciosamente); **join da thread de fundo com timeout de 5 s** (nova tentativa após 500 ms em `main.rs`, como na captura).

## Testes

Resultados reais medidos nesta VM (Linux, Bun), em 2026-12-09:

* **`bun x tsc --noEmit`: 0 erros.** (A primeira execução expôs 12 erros de `exactOptionalPropertyTypes` nas novas propriedades opcionais do contrato; corrigidos com o padrão do repo `?: X | undefined` em `src/types/overlay.ts`.)
* **Frontend — vitest (suíte completa): 368/368 passaram (34 arquivos).** Incluídos os 7 testes novos da Fase 09.1 (§18/§20): 5 em `src/stores/useOverlayStore.test.tsx` e 2 em `src/hooks/useOverlayManager.test.tsx`. (1 falha inicial no teste de `refreshAll`: o `startSession()` já chamava `getStatus` uma vez; corrigido limpando os três mocks antes do `refreshAll` medido.)
* **`bun run desktop:frontend`: OK** (Vite build, 2140 módulos, 5,95 s).
* **ESLint: limpo nos arquivos da Fase 09.1** (lint direcionado nos 10 arquivos frontend alterados/criados: 0 problemas). A varredura completa do repo é lenta aqui e uma execução concorrente às edições reportou problemas em arquivos não tocados por esta fase; a rechecagem confirma 1 erro prettier pré-existente em `src/services/windowService.ts:137` (último commit `5c9c059`, Fase 08.3) — fora do escopo.
* **Não executados aqui:** `cargo test`, `cargo check --locked`, testes de integração nativos e `pytest` (backend Python inalterado nesta fase, exceto documentação) — pendentes no Windows do Miguel, sem `cargo` nesta VM. Comandos para o Miguel:
  ```powershell
  cargo check --locked --manifest-path src-tauri/Cargo.toml
  bun run desktop:test:rust
  ```

---

## Verificação de Integridade (PowerShell)

**Concluída em 10/12/2026** — artefato homologado no Windows do Miguel:

- Tamanho: 4.108.313 bytes (3,92 MiB)
- SHA-256: `c4065321f1b9e3d9b6ffc19e6da298602e870b8d8df87d66abad37a07fa21d96`

Comandos usados (PowerShell):

```powershell
Get-Item "Nexa AI Player_0.9.1_x64-setup.exe" | Select-Object Name, Length
Get-FileHash "Nexa AI Player_0.9.1_x64-setup.exe" -Algorithm SHA256
```

Tamanho e hash registrados aqui e no relatório — nenhum valor inventado.

## Medições

Ver `docs/relatorio-fase-09.md` (seções 10, 14, 21 e 22) e `docs/benchmark-fase-09-windows.json` (status `completed`, valores registrados em 10/12/2026). **Ressalva da auditoria da Fase 09.1 (§5):** o instrumento de coleta não isolou a árvore de processos do Nexa e o endpoint de métricas estava incorreto — os valores de CPU/RAM são um registro preliminar, não comprovação das metas. Metas ainda sem comprovação: inicialização do overlay abaixo de 1,5 s; geometria abaixo de 100 ms; regressão do FPS de captura inferior a 5%. Estabilidade de 30 min executada; 12 ciclos informados (meta: pelo menos 10). **Não repetir o benchmark nativo de 75 minutos da Fase 08** se os componentes nativos da captura permanecerem inalterados.

## Pendências conhecidas (não bloqueiam o uso)

* **Entrega da concessão do overlay (§9)** — pendente: Python conceder orçamento ao consumidor do overlay + frontend encaminhar por IPC próprio (detalhes em `docs/relatorio-fase-09.md`, seção 21.2 e no comentário de `capture_set_resource_budget` em `main.rs`). Único item crítico restante da auditoria da Fase 09.1 (88/100).
* **Correção do instrumento de benchmark** — pendente (obrigatório pela auditoria da Fase 09.1, §5): coleta vinculada ao PID raiz do Nexa, métricas medidas pelo coletor (não fixas nem digitadas) e endpoint correto de FPS/latência, antes de repetir a homologação.
* **SHA-256 do instalador 0.8.5 a recalcular** sobre o instalador real (herdado da Fase 08.6).
* O checklist da §26 da especificação (44 requisitos) está em `docs/relatorio-fase-09.md`, seção 21.15: 41 concluídos, 1 pendente (entrega da concessão §9), 2 a revalidar com o instrumento corrigido (homologação física §21 e suas metas de desempenho).

## Fase 09.1.1 — correção do travamento do teste de encerramento

No Windows, o `cargo test overlay` (107 testes) travava por mais de 60 s em `shutdown_with_blocked_thread_is_bounded`; os outros 106 passavam. Causa: o `shutdown()` usava um `lock()` bloqueante no bloqueio interno após o join — e o teste segura esse bloqueio durante a chamada, o que travava para sempre (o `Mutex` não é reentrante). Correção em `src-tauri/src/overlay/overlay_manager.rs`: aquisição do bloqueio com prazo de 500 ms (`StopFailed` + nova tentativa, sem travar) e o `tick()` re-verifica `stopping` logo após adquirir o bloqueio, saindo prontamente no encerramento. Detalhes em `docs/relatorio-fase-09.md`, seção 21.17. **Re-teste concluído no Windows do Miguel em 10/12/2026:** suíte `overlay` 107/107, com o teste de encerramento finalizado em 0,57 s; suíte Rust completa 404 passaram, 0 falharam, 1 ignorado.

---

## Validação no Windows (10/12/2026)

- **Rust (cargo test):** 404 passaram, 0 falharam, 1 ignorado (107/107 no módulo overlay); cargo check --locked aprovado.
- **Frontend (vitest + vite build):** 368 passaram, 0 falharam; build concluído sem erros.
- **Python (pytest):** 87 passaram, 0 falharam.
- **Ajustes de homologação desktop:** process_start_time em overlayContracts.ts alinhado ao FILETIME de 64 bits do Windows (z.number().nonnegative().optional()) e stopOverlay() em useOverlayStore.ts preservando available/capabilities ao encerrar a sessão.
- **Homologação física:** ver subseção abaixo.

### Homologação Física (Release 0.9.1)

- **75 minutos executados** (incluindo 30 minutos de estabilidade contínua) + **12 ciclos** de criação e destruição da janela flutuante com **0 sessões abandonadas**.
- **Impacto medido (árvore de processos Nexa):** RAM adicional `-20.27 MB` (meta `< +60 MB`), CPU adicional `-0.13 p.p.` (meta `< +1 p.p.`), RAM após ocultar `862.91 MB`, RAM após encerrar `917.0 MB`.
- **Ressalva (auditoria da Fase 09.1, §5):** os valores acima são um registro preliminar — a coleta por nome de processo não isolou a árvore do Nexa, por isso as variações de RAM/CPU entre cenários refletem também outros processos do sistema; as metas de inicialização, geometria e FPS seguem sem comprovação até a repetição com o instrumento corrigido.

## Auditoria da Fase 09.1 — 10/12/2026 (nota 88/100)

**Documento:** `workspace/user/files/Nexa_AI_Player_Auditoria_Fase_09_1.pdf` (8 páginas, seções 1–6, ReportLab, 10/12/2026 16:13). **Nota: 88/100** (Fase 09: 82/100 — avanço de 6 pontos). A auditoria confirma a evolução das correções e os registros de compilação Windows e da homologação, sem exigir reconstrução de componentes, mas **não aprova definitivamente a fase**: a integração com o Resource Registry continua incompleta e o instrumento de benchmark precisa ser corrigido antes de repetir a homologação.

| Critério | Nota |
|---|---|
| Funcionalidades | 23/25 |
| Arquitetura | 19/20 |
| Qualidade do código | 13/15 |
| Segurança | 12/15 |
| Desempenho | 7/10 |
| Testes automatizados | 10/10 |
| Documentação | 4/5 |

**Confirmado:** 859 testes aprovados (87 Python, reproduzidos pela auditoria em 1,99 s; 404 Rust, 1 ignorado, incluindo 107/107 do overlay; 368 Vitest em 34 arquivos). Instalador 3,92 MiB com SHA-256 registrado e consistente entre relatório e JSON. Homologação de 75 min registrada com ressalvas; 12 ciclos informados.

**Obrigatório — integração do Resource Registry (§9):** pendente. O Python lista o consumidor como `overlay` (P2, 0 MB) e o Rust registra `floating_overlay` (P3); o frontend só encaminha a concessão de `visual_capture`. Falta o Python conceder orçamento ao consumidor do overlay e o frontend encaminhá-lo por IPC próprio, com as garantias de identidade — decisão de protocolo do Miguel. A rota POST de negociação da concessão precisa ser homologada em runtime (allowlist do bridge).

**Obrigatório — metodologia do benchmark (§5 da auditoria):** a coleta por nome (`Get-Process`) não identifica a árvore real de processos do Nexa (o PID lançado nunca é usado para filtrar); frequência efetiva (2,0/1,0 Hz), sessões abandonadas (0) e ciclos (12, digitados) são valores fixos ou informados, sem medição pelo coletor; o endpoint de métricas está incorreto (`http://127.0.0`), por isso FPS e latência ficam nulos. O benchmark atual fica como registro preliminar. Metas sem comprovação: inicialização < 1,5 s, geometria < 100 ms, regressão de FPS < 5%; CPU/RAM adicionais são medição não isolada. Detalhes em `docs/relatorio-fase-09.md`, seção 22.4.

**Estado após a auditoria:** concluídos — testes Rust e cargo check no Windows, build Release 0.9.1 com SHA-256, homologação física de 75 min. Pendente — só a entrega da concessão (§9) e a correção do instrumento de benchmark antes da próxima homologação. O checklist da §26 da especificação (44 requisitos) passa a 41 concluídos, 1 pendente (§9), 2 a revalidar com o novo instrumento (homologação física §21 e suas metas de desempenho).
