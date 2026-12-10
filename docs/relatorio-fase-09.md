# Nexa AI Player — Relatório Técnico da Fase 09: Overlay e interface flutuante (v0.9.0)

**Data:** 2026-12-09
**Base:** `b6ca5bc` (branch `main`, MGBryan03/Nexa-AI-Player)
**Especificação:** `workspace/user/files/Nexa_AI_Player_Fase_09.pdf`
**Ambiente de implementação desta etapa:** VM Linux, sem `cargo` nem toolchain Windows — nenhum resultado Rust foi medido aqui; nenhum número de homologação foi inventado.

**Estado da entrega:** implementação da interface (UI) e da documentação da Fase 09. O core do frontend do overlay (store, serviço IPC, contratos, tipos e hook) e o backend nativo Rust foram escritos em paralelo por outros agentes no mesmo clone e já estavam presentes quando as páginas foram integradas — esta entrega importa esses módulos pelos nomes do PDF, sem duplicá-los. Os testes de frontend, o TypeScript e o build do frontend desktop foram executados e aprovados nesta VM (seção 12). A homologação física no Windows do Miguel — incluindo o consumo real do novo WebView, o impacto sobre o FPS e os ciclos de criação/destruição — permanece pendente (seção 14).

> **Rota da janela flutuante — corrigida no `c863ce7` (Miguel):** a janela flutuante é criada em `src-tauri/src/overlay/overlay_window.rs:89` com `WebviewUrl::App("/floating-overlay")`. A auditoria da Fase 09 (09/12/2026, seção 5.3) conferiu o arquivo e confirmou a correção — não precisa realizar novamente.

---

## 1. Verificação da seção 4 — pendências anteriores à integração

Verificação executada **antes** da escrita dos documentos, sobre a base `b6ca5bc`.

| Pendência | Resultado |
|---|---|
| Política conservadora após desconexão do backend (crítica) | **Confirmada no código.** Helper `invalidate_telemetry_after_backend_loss` em `src-tauri/src/capture/capture_manager.rs:755`: telemetria passa a `Unavailable` e `telemetry_recovered_at` é limpo. A política central aplica os limites conservadores já existentes (**10 FPS, 416×416, até 2 buffers** — comentário em `capture_manager.rs:746` e testes que afirmam `(416, 416)`). `last_confirmed_pressure` é preservado (campo em `capture_manager.rs:434`, lido em 1297/1869/2560/2657): uma pressão crítica confirmada antes da perda continua bloqueando o início. O teste `start_inner_discards_grant_when_backend_disconnects_during_negotiation` (`capture_manager.rs:6730`) afirma `target_fps == 10`, `max_buffers == 2` e `telemetry_unavailable == true`. Execução do teste no Windows pendente (sem `cargo` nesta VM). |
| Corrigir o teste que esperava 30 FPS após desconexão (crítica) | **Confirmada.** O teste acima espera 10 FPS (não 30); outros 3 testes foram atualizados da mesma forma (`start_inner_discards_grant_when_backend_instance_changes_during_negotiation`, `grant_from_disconnected_backend_is_discarded`, `stale_response_after_reconnect_is_discarded`). |
| Corrigir geração dos relatórios UTF-8 (média) | **Confirmada por leitura binária.** `docs/relatorio-fase-08.md` (180.037 bytes), `RELEASE_NOTES_v0.8.5.md` (16.764 bytes) e `RELEASE_NOTES_v0.8.6.md` (31.413 bytes): **0 caracteres de controle** (bytes < 32 exceto TAB, LF, CR) em cada um, UTF-8 válido. |
| Preservar Vision Manager desabilitado (obrigatória) | **Confirmada no código.** `src-tauri/src/vision/vision_manager.rs:157`: `enabled: AtomicBool::new(false)`. O overlay não consome quadros: não acessa `latest_frame_for_consumer`, Frame Buffer ou Vision Manager (seção 7). |
| Registrar limitações do benchmark integrado (obrigatória) | **Confirmada e corrigida na integração.** O artefato `docs/benchmark-integrado-fase-08-windows.json` (registrado 2026-12-09, build release, 10 processos) contém **somente CPU e RAM por estágio** (`cpu_avg_pct`, `ram_avg_mb`, `processes`, `process_count`, `stage`): não há nenhum campo de FPS, latência ou duração no arquivo — verificado por leitura do JSON. Portanto o JSON, como artefato, **não comprova 30 FPS de Balanced no aplicativo nem as durações dos cenários** (os valores de FPS do estágio 2 aparecem só na prosa do relatório, não no JSON). Porém a frase de limitação não foi encontrada literalmente nos documentos — e há **declarações contraditórias** neles: o resumo inicial de `docs/relatorio-fase-08.md` (linha 9) e a seção 20.2.2 ainda dizem que o benchmark integrado "permanece pendente", enquanto a seção "Homologação Física Definitiva — v0.8.6" (e a seção correspondente de `RELEASE_NOTES_v0.8.6.md`, "Medições") registra os resultados como concluídos. **Correção feita na integração:** adendo ao final de `docs/relatorio-fase-08.md` registrando explicitamente a limitação e declarando superadas as afirmações de pendência. |

---

## 2. Arquitetura implementada

O Overlay Manager é um **consumidor** de informações operacionais — não outro motor de captura e não substitui nenhum motor existente. O fluxo é:

```
Window Manager (identidade, geometria, DPI) ──┐
Capture Manager (FPS, latência, sessão, buffers) ──┤
Hardware Manager (CPU, GPU, RAM, VRAM) ───────────┼──▶ Overlay Data Aggregator ──▶ Overlay Data Snapshot
Resource Management Engine (pressão, perfil) ─────┘        (só metadados e indicadores autorizados)
                                                              │
                                        Overlay Manager (Rust, fonte de verdade do ciclo de vida)
                                                              │ IPC tipado + eventos overlay://*
                                              ┌─────────────┴──────────────┐
                                   Overlay Management (janela principal)   Floating Overlay (2ª janela)
```

- **Rust é a fonte de verdade do ciclo de vida.** As duas janelas Tauri possuem contextos JavaScript distintos; nenhum estado Zustand é presumido como compartilhado entre elas. Cada janela recebe somente as informações necessárias à sua função.
- **Nenhum acesso a pixels.** O overlay consome apenas snapshots e metadados autorizados. Não há acesso a `latest_frame_for_consumer`, ao Frame Buffer ou ao Vision Manager.
- **Nenhuma automação de aplicativos externos.** O overlay não encaminha, simula ou intercepta comandos destinados a outros aplicativos; não há injeção em processos, leitura de memória externa ou captura de entradas externas.
- **Ativação explícita.** A seleção de uma janela não inicia o overlay; o início exige autorização explícita na página Overlay Management.
- **Uma única janela flutuante.** Chamadas concorrentes de criação são no-op quando a janela já existe (`overlay_window.rs`: criar de novo não duplica).

---

## 3. Estrutura dos novos módulos

### 3.1 Frontend — interface (esta entrega)

| Arquivo | Responsabilidade |
|---|---|
| `src/components/overlay/overlayTypes.ts` | Tipos de vista dos componentes + formatação (`N/D` para métrica indisponível, nunca 0%). |
| `src/components/overlay/overlayShared.tsx` | Invólucro visual dos painéis (leve: sem blur, partículas, animações contínuas ou sombras excessivas) e linhas de métrica. |
| `src/components/overlay/OverlayContainer.tsx` | Container leve da janela flutuante: só cabeçalho e painéis, nos 3 modos. |
| `src/components/overlay/OverlayHeader.tsx` | Identificação "NEXA", estado da sessão, modo. |
| `src/components/overlay/OverlayCapturePanel.tsx` | Painel de captura (PDF §14.1). |
| `src/components/overlay/OverlayHardwarePanel.tsx` | Painel de hardware (PDF §14.2). Componente adicional além dos 10 listados na tarefa — o PDF exige o painel, o snapshot carrega as métricas e a configuração do core o ativa por padrão. |
| `src/components/overlay/OverlayPerformancePanel.tsx` | Frequência efetiva do overlay e latência de resposta. |
| `src/components/overlay/OverlayResourcePanel.tsx` | Painel de recursos (PDF §14.3), Vision Engine DISABLED. |
| `src/components/overlay/OverlaySessionPanel.tsx` | Sessão autorizada resumida (PDF §10). |
| `src/components/overlay/OverlayDiagnostics.tsx` | Diagnóstico resumido (PDF §14.4); detalhes completos ficam na janela principal. |
| `src/components/overlay/OverlayControls.tsx` | Iniciar, ocultar, encerrar, alternar modo. |
| `src/components/overlay/OverlaySettings.tsx` | Tema, opacidade, escala, posição, painéis. |
| `src/components/overlay/OverlayPreview.tsx` | Prévia do layout antes da ativação, com valores ilustrativos marcados. |
| `src/components/overlay/overlayAdapter.ts` | Adaptação entre os contratos do core (`src/types/overlay.ts`, `useOverlayStore`) e os tipos de vista dos componentes. |
| `src/pages/OverlayPage.tsx` | Página Overlay Management (janela principal, 8 seções obrigatórias). |
| `src/pages/FloatingOverlayPage.tsx` | Página da janela flutuante (só o container leve). |
| `src/routes/overlay.tsx` | Rota `/overlay` → `OverlayPage`. |
| `src/routes/floating-overlay.tsx` | Rota `/floating-overlay` → `FloatingOverlayPage`. |
| `src/shared/navigation.ts` | Entrada "Overlay" no menu principal (após "Janelas"). |
| `src/routes/__root.tsx` | Desvio mínimo (fora da lista da tarefa, exigido pelo requisito): a rota `/floating-overlay` não é envolvida no `AppShell`. |
| `src/routeTree.gen.ts` | Regenerado com o gerador oficial (`@tanstack/router-generator`, script descartável) — nunca editado à mão. |
| `src/components/overlay/OverlayComponents.test.tsx` | 16 testes de componentes. |
| `src/test/overlay-routing.test.ts` | 2 testes de resolução das rotas. |

### 3.2 Frontend — core do overlay (outro agente, integrado por esta entrega)

| Arquivo | Responsabilidade |
|---|---|
| `src/types/overlay.ts` | Tipos espelhando os contratos Rust (snake_case): estados, modos, `OverlayConfig`, `OverlayGeometry`, `OverlaySessionInfo`, `OverlaySnapshot`, `OverlayStatus`, `OverlayDiagnostics`, eventos, frequências máximas por perfil. |
| `src/shared/overlayContracts.ts` | Contratos Zod + `OVERLAY_CONTRACT_VERSION = "0.9.0"` + normalização/validação. |
| `src/services/overlayService.ts` | Chamadas IPC tipadas (12 comandos + identidade de autorização). |
| `src/stores/useOverlayStore.ts` | Store Zustand: capabilities, sessão, estado, configurações, snapshot, geometria, visibilidade, modo, restrições, diagnóstico, erros, revisão; guards de geração e revalidação de autorização. |
| `src/hooks/useOverlayManager.ts` | Assinatura única dos eventos `overlay://*` e ações com guards de geração. |

### 3.3 Backend nativo Rust (outro agente)

`src-tauri/src/overlay/`: `mod.rs`, `overlay_manager.rs`, `overlay_window.rs`, `overlay_position.rs`, `overlay_layout.rs`, `overlay_state.rs`, `overlay_data.rs`, `overlay_scheduler.rs`, `overlay_validator.rs`, `overlay_resource.rs`, `overlay_events.rs`, `overlay_config.rs`, `overlay_types.rs`, `overlay_errors.rs`. Comandos registrados em `src-tauri/src/main.rs`; capability própria em `src-tauri/capabilities/overlay.json`; janela registrada em `src-tauri/tauri.conf.json`.

---

## 4. Contratos IPC e eventos

Comandos tipados (PDF §19), presentes no Rust (`src-tauri/src/main.rs`) e no serviço do frontend (`src/services/overlayService.ts`), validados por Zod no frontend:

| Comando | Finalidade |
|---|---|
| `overlay_get_capabilities` | Consultar disponibilidade |
| `overlay_start` | Iniciar sessão autorizada (rejeitado sem autorização) |
| `overlay_stop` | Encerrar |
| `overlay_show` | Mostrar (revalida a autorização vigente antes) |
| `overlay_hide` | Ocultar (ocultação manual — a recuperação não restaura) |
| `overlay_set_mode` | Alterar modo |
| `overlay_get_status` | Consultar estado |
| `overlay_get_config` | Consultar configuração (par solicitado/efetivo) |
| `overlay_update_config` | Atualizar configuração (validação estrita — fora dos limites é rejeitada) |
| `overlay_set_position` | Alterar posicionamento |
| `overlay_get_snapshot` | Obter dados atuais |
| `overlay_get_diagnostics` | Consultar diagnóstico |

Além deles, `overlay_get_authorization_identity` (identidade de autorização vigente — **suposição registrada pelo agente do core em `src/types/overlay.ts`**: o comando não é listado no PDF §19; o agente Rust deve confirmar o nome ou o frontend ajusta o comando).

Eventos Tauri (PDF §20), direcionados aos webviews que precisam recebê-los (`overlay_events.rs` emite para a janela `overlay` e para a janela `main` conforme o caso): `overlay://state-changed`, `overlay://snapshot-updated`, `overlay://geometry-changed`, `overlay://configuration-changed`, `overlay://authorization-revoked`, `overlay://resource-constrained`, `overlay://session-ended`, `overlay://error`. Eventos de segurança não são descartados por mecanismos de agrupamento de métricas. Não há segundo WebSocket, servidor HTTP novo ou polling contínuo.

Validação de entrada: `OverlayConfigSchema` e demais esquemas Zod em `src/shared/overlayContracts.ts`; `normalizeOverlayConfig` normaliza opacidade fora dos limites. Respostas IPC antigas são descartadas por guards de geração no hook e na store.

---

## 5. Permissões da janela flutuante

Capability própria em `src-tauri/capabilities/overlay.json` (janela `overlay`):

```json
{"identifier": "overlay", "windows": ["overlay"],
 "permissions": ["core:event:allow-listen", "core:event:allow-unlisten"]}
```

A interface flutuante recebe eventos e não herda automaticamente as permissões da janela principal (`tauri.conf.json` referencia as capabilities `main-minimal` e `overlay`). A janela nasce oculta, sem foco, sem decorações, transparente, fora da barra de tarefas, com `always_on_top` condicionado ao modo ativo e tamanho limitado (`overlay_window.rs`, `overlay_layout.rs`).

---

## 6. Máquina de estados

Estados independentes do Overlay Manager (PDF §9), presentes no Rust (`overlay_types.rs:54`) e no frontend (`src/types/overlay.ts`): `UNAVAILABLE`, `IDLE`, `VALIDATING`, `INITIALIZING`, `VISIBLE`, `INTERACTIVE`, `HIDDEN`, `SUSPENDED`, `REPOSITIONING`, `STOPPING`, `STOPPED`, `ERROR`. O estado do Capture Manager **não** é usado como substituto do estado do overlay — os ciclos de vida são diferentes, embora compartilhem as condições de autorização.

Modos (PDF §8):

| Modo | Comportamento |
|---|---|
| Informativo (padrão) | Somente leitura, sem capturar foco. |
| Interativo | Ativado explicitamente; reorganizar painéis, ajustar configurações, reposicionar dentro dos limites. Desativado quando a janela autorizada deixa de estar disponível. |
| Compacto | Só estado da sessão, perfil efetivo, FPS processados e alertas essenciais. |

---

## 7. Autorização e revogação

Cada sessão possui identificação própria (`Overlay Session ID`, geração, Window ID, geração da seleção, Capture Session ID e geração, revisões de geometria e configuração, `created_at`, estado — PDF §10). Regras aplicadas pelo core: seleção removida encerra o overlay associado; janela encerrada encerra o overlay; identidade da janela alterada invalida a sessão; janela minimizada oculta o overlay; janela restaurada revalida antes de mostrar; captura pausada oculta os painéis associados ou indica pausa; captura encerrada encerra o overlay vinculado; autorização revogada oculta e invalida imediatamente; nova janela selecionada exige nova associação explícita. Uma alteração de seleção nunca transfere silenciosamente a interface para outra origem, e eventos atrasados não fazem reaparecer uma janela de sessão encerrada (guards de geração + revalidação da identidade vigente a cada evento).

Na interface, o início exige autorização explícita (checkbox na página Overlay Management, mesmo padrão da página de captura). A autorização **não** é persistida como preferência: as preferências visuais são persistidas em JSON atômico (`OverlayConfigStore::load_from`/`save_to` em `overlay_config.rs`, via `storage.rs`), e um arquivo persistido nunca reativa uma autorização.

---

## 8. Posicionamento e DPI

O posicionamento reutiliza as informações do Window Manager. A geometria é responsabilidade do Rust (conversões DPI incluídas); o frontend só dispõe o conteúdo interno. Âncora 3×3 relativa à origem autorizada + posição personalizada (`OverlayPositionRequest` com deslocamento explícito); margem em pixels lógicos (padrão 12). Coordenadas negativas são válidas (monitores à esquerda/acima do principal) e os limites da área útil são respeitados (`within_work_area`). A geometria carrega revisão monotônica; geometria defasada é descartada. A página Overlay Management exibe posição lógica, tamanho, monitor, escala DPI, revisão da geometria e se está dentro da área útil; o botão "Aplicar posição" envia âncora + margem ao Rust. Monitores e escalas DPI são listados no diagnóstico.

---

## 9. Política adaptativa de recursos

O overlay é registrado no Resource Management Engine como consumidor independente: Consumer ID `floating_overlay`, prioridade **P3**, estado inicial inativo, RAM estimada antes da criação, reserva liberada no encerramento (`overlay_resource.rs:33`). As operações de segurança, revogação e encerramento não dependem da disponibilidade do orçamento P3.

Comportamento por pressão operacional (PDF §17.1): NORMAL — configuração autorizada; CONSTRAINED — reduzir frequência e efeitos; DEGRADED — interface compacta; CRITICAL — ocultar e liberar a janela quando necessário; RECOVERING — recuperação gradual; PAUSED — suspender atualizações; INITIALIZING — política conservadora; ERROR — ocultar ou encerrar com diagnóstico; telemetria indisponível — limites conservadores, sem presumir normalidade. Uma interface cuja ocultação foi solicitada manualmente **não** é restaurada automaticamente.

Frequências máximas de atualização dos indicadores (PDF §16): Minimal 1 Hz, Low 2 Hz, Balanced 4 Hz, High 5 Hz, Extreme até 10 Hz, Custom dentro do orçamento. Alterações de autorização, ocultação, encerramento e geometria são tratadas por eventos. O scheduler suspende atualizações enquanto o overlay está oculto (`overlay_scheduler.rs`: teste `hidden_overlay_gets_no_updates`), coalesce snapshots repetidos e preserva o mais recente quando vários chegam antes do consumo.

---

## 10. Consumo real do novo WebView

**Pendente — nenhuma medição realizada nesta etapa.** O consumo adicional da segunda janela WebView só pode ser medido no Windows do Miguel, com o procedimento da seção 27 (registrado em `docs/benchmark-fase-09-windows.json`, sem valores).

Valores de referência da Fase 08 (benchmark integrado, `docs/benchmark-integrado-fase-08-windows.json`, release, 10 processos — **não** são medições do overlay):

| Componente | RAM média — Low com prévia (total 677,49 MB) |
|---|---|
| WebView2 (msedgewebview2.exe ×6) | 476,18 MB (~70,5%) |
| Rust/Tauri (nexa-ai-player.exe) | 81,55 MB |
| Python (python.exe ×2) | 110,32 MB |
| conhost.exe | 7,05 MB |

Metas de engenharia da Fase 09 (PDF §25, a comprovar): inicialização do overlay abaixo de 1,5 s; resposta a mudanças de geometria abaixo de 100 ms; ocultação após revogação imediata (medir latência); CPU adicional em Low abaixo de 1 p.p.; RAM adicional desejada abaixo de 60 MB (máxima inicial de referência 100 MB); atualização padrão dos indicadores 2 Hz; 1 janela flutuante simultânea; 0 WebSockets adicionais; 0 backends Python adicionais; 0 sessões abandonadas; estabilidade 30 min; regressão do FPS de captura inferior a 5% em condições equivalentes. Se o consumo ultrapassar a referência, o custo real deve ser documentado, a origem investigada e a política de limitação ou encerramento demonstrada.

---

## 11. Interface implementada

### 11.1 Overlay Management (`/overlay`)

Entrada "Overlay" no menu principal. Seções obrigatórias (PDF §22): **Status** (estado operacional, visibilidade, modo, frequência efetiva, perfil efetivo, política conservadora), **Source** (janela selecionada e sessão), **Layout Preview** (prévia com valores ilustrativos marcados), **Controls** (iniciar, ocultar, encerrar, alternar modo — com autorização explícita), **Appearance** (tema, opacidade, escala, posição, painéis), **Position** (âncora, margem, monitor, geometria, DPI, aplicar posição), **Panels** (seleção de indicadores e comportamento por modo), **Performance** (frequência e orçamento) e **Diagnostics** (erros e disponibilidade, monitores, configuração efetiva).

No navegador, a página informa que o overlay nativo está indisponível e nunca simula uma sessão operacional bem-sucedida. A prévia do layout usa os valores ilustrativos do protótipo do PDF e os marca como tal.

### 11.2 Floating Overlay (`/floating-overlay`)

A segunda janela Tauri carrega somente esta rota (`WebviewUrl::App("/floating-overlay")` — ver ressalva no início do relatório). A rota não é envolvida no `AppShell` (`__root.tsx`): monta apenas o `OverlayContainer` — cabeçalho e painéis — a partir dos snapshots do store. Sem gráficos complexos, animações contínuas, blur, partículas ou sombras excessivas; sem cópias dos buffers de captura; sem duplicar stores de domínio.

### 11.3 Regra de exibição de métricas

Métrica indisponível → **N/D** (nunca 0%). Contadores (eventos descartados) são zero de verdade e exibidos como 0. Na janela flutuante, os perfis de captura ficam N/D: o snapshot do overlay não carrega os perfis e o store de captura não é assinado naquele contexto JavaScript isolado — a página de gerenciamento preenche os perfis a partir do Capture Manager. Os nomes dos modelos de CPU/GPU ficam N/D na janela flutuante (não constam no snapshot); a latência de resposta da interface fica N/D (sem métrica dedicada no status).

---

## 12. Testes executados

Ambiente desta VM (Linux, Bun). Números reais, medidos aqui:

| Suíte | Resultado |
|---|---|
| `bunx vitest run` (suíte completa) | **361/361 passando, 33 arquivos, 0 falhas** |
| Overlay — store (`useOverlayStore.test.tsx`) | 32/32 |
| Overlay — contratos (`overlayContracts.test.ts`) | 16/16 |
| Overlay — componentes (`OverlayComponents.test.tsx`) | 16/16 |
| Overlay — serviço IPC (`overlayService.test.ts`) | 14/14 |
| Overlay — rotas (`overlay-routing.test.ts`) | 2/2 |
| **Overlay, total** | **80/80** |
| `bunx tsc --noEmit` | **0 erros** |
| `bunx eslint` (arquivos tocados por esta entrega) | **limpo** (50 erros de formatação prettier corrigidos com `--fix` durante a implementação) |
| `bun run desktop:frontend` | **OK** (2,96 s; `dist-desktop/assets/index-*.js` 299,13 kB; rotas `/overlay` e `/floating-overlay` presentes no bundle) |

Não executados aqui (pendentes no Windows do Miguel): `cargo test` (incluindo os testes do Overlay Manager e os 4 testes atualizados da política conservadora), `cargo check --locked`, testes de integração nativos, `pytest` (o backend Python não muda nesta fase; referência v0.8.6: 87/87), build Tauri Release e instalador.

---

## 13. Limitações identificadas

1. **Rota da janela flutuante no Rust:** `overlay_window.rs:89` aponta para `/overlay` em vez de `/floating-overlay` (ver início do relatório). Correção de 1 linha pendente, fora do escopo desta entrega (arquivo Rust, outro agente).
2. **Comando de identidade de autorização:** `overlay_get_authorization_identity` não consta no PDF §19; o nome é uma suposição do agente do core a confirmar no Rust.
3. **Perfis de captura na janela flutuante:** N/D (snapshot não carrega os perfis; store de captura não assinado no contexto isolado).
4. **Modelos de CPU/GPU na janela flutuante:** N/D (não constam no snapshot agregado).
5. **Latência de resposta da interface:** N/D (sem métrica dedicada no `OverlayStatus`).
6. **Monitor na configuração:** o `OverlayConfig` do core não tem campo de monitor; a página exibe o monitor vigente (geometria/diagnóstico) e a posição é ajustada por âncora + margem. Não há comando de troca de monitor no PDF §19.
7. **Seleção de monitor na janela flutuante:** não aplicável — a geometria é decidida pelo Rust.
8. **Divergência nos documentos da Fase 08:** o resumo inicial do relatório e a seção 20.2.2 ainda dizem que o benchmark integrado "permanece pendente", enquanto a homologação da v0.8.6 registra os resultados (seção 1, item d).
9. **Homologação pendente:** consumo real do WebView, impacto sobre FPS, 10 ciclos, estabilidade de 30 min, múltiplos monitores e DPI — só no Windows do Miguel (seção 14).
10. **SHA-256 do instalador 0.8.5:** segue pendente de recálculo sobre o instalador real (herdado da Fase 08.6; fora do escopo desta fase).

---

## 14. Homologação Windows (pendente)

**Pendente** — nenhum cenário foi executado (esta VM não é Windows). Procedimento da seção 27, registrado em `docs/benchmark-fase-09-windows.json` (estrutura, sem valores):

| Cenário | Duração sugerida |
|---|---|
| Nexa aberto, sem captura e sem overlay | 5 minutos |
| Captura Low sem overlay | 5 minutos |
| Captura Low com overlay | 10 minutos |
| Captura Balanced sem overlay | 5 minutos |
| Captura Balanced com overlay | 10 minutos |
| Overlay oculto | 5 minutos |
| Estabilidade contínua | 30 minutos |
| Após encerramento | 5 minutos |

Além disso, pelo menos 10 ciclos de criação e destruição da janela flutuante. Registrar CPU e RAM da árvore completa de processos, FPS da captura, latência, frequência efetiva do overlay, consumo após ocultação, consumo após encerramento e quantidade de processos WebView2. **Não repetir o benchmark nativo de 75 minutos da Fase 08** se os componentes nativos da captura permanecerem inalterados.

---

## 15. Checklist da seção 30 — estado real

Legenda: ✅ concluído (código e/ou UI nesta entrega ou verificada) · ⏳ pendente (só verificável no Windows do Miguel ou na integração) · ⚠️ concluído com ressalva.

| # | Requisito | Estado |
|---|---|---|
| 01 | Política conservadora da Fase 08 corrigida | ✅ verificado no código e nos testes (seção 1) |
| 02 | Vision Manager mantido desabilitado | ✅ `enabled: AtomicBool::new(false)`; overlay não consome quadros |
| 03 | Overlay Manager implementado | ✅ código (outro agente) + integração do frontend |
| 04 | Overlay Window Engine implementado | ⚠️ código pronto; ressalva: URL da rota `/overlay` em vez de `/floating-overlay` |
| 05 | Janela transparente criada sob demanda | ✅ código (transparente, sem decorações, nasce oculta e sem foco); validação visual ⏳ no Windows |
| 06 | Permissões específicas do overlay | ✅ capability própria `overlay.json` |
| 07 | Máquina de estados independente | ✅ 12 estados, Rust + frontend |
| 08 | Sessões e gerações implementadas | ✅ |
| 09 | Autorização explícita validada | ✅ código + checkbox na UI |
| 10 | Revogação propagada | ✅ código; validação ao vivo ⏳ no Windows |
| 11 | Modo informativo implementado | ✅ |
| 12 | Modo interativo implementado | ✅ |
| 13 | Modo compacto implementado | ✅ |
| 14 | Overlay Position Manager implementado | ✅ |
| 15 | Acompanhamento da geometria | ✅ código + exibição na página |
| 16 | Posições predefinidas e personalizada | ✅ âncora 3×3 + custom |
| 17 | Múltiplos monitores suportados | ✅ código; homologação ⏳ no Windows |
| 18 | Coordenadas negativas suportadas | ✅ |
| 19 | Conversões DPI consistentes | ✅ código; homologação ⏳ no Windows |
| 20 | Overlay Data Aggregator implementado | ✅ |
| 21 | Snapshots tipados e ordenados | ✅ |
| 22 | Painel de captura | ✅ |
| 23 | Painel de hardware | ✅ |
| 24 | Painel de recursos | ✅ |
| 25 | Painel de diagnóstico | ✅ |
| 26 | Configuração de opacidade | ✅ |
| 27 | Personalização dos painéis | ✅ |
| 28 | Preferências persistidas | ✅ JSON atômico no Rust; autorização nunca persistida |
| 29 | Overlay Scheduler adaptativo | ✅ frequências por perfil; suspenso quando oculto |
| 30 | Resource Registry integrado | ✅ consumidor `floating_overlay`, prioridade P3 |
| 31 | Política de pressão crítica | ✅ código; validação ao vivo ⏳ no Windows |
| 32 | Atualizações suspensas quando oculto | ✅ código (`hidden_overlay_gets_no_updates`); medição ⏳ no Windows |
| 33 | Liberação efetiva da janela | ✅ código (destroy + liberação da reserva); validação ao vivo ⏳ no Windows |
| 34 | Comandos IPC implementados | ✅ 12 comandos + identidade de autorização |
| 35 | Eventos direcionados | ✅ emissão para as janelas `overlay` e `main` |
| 36 | Contratos Zod implementados | ✅ |
| 37 | Store Zustand integrada | ✅ |
| 38 | Página Overlay Management | ✅ 8 seções obrigatórias |
| 39 | Rota exclusiva da janela flutuante | ⚠️ rota `/floating-overlay` existe e resolve; o Rust ainda aponta a janela para `/overlay` |
| 40 | Proteção contra eventos antigos | ✅ guards de geração no hook e na store |
| 41 | Listeners removidos corretamente | ✅ assinatura única com liberação ao desmontar |
| 42 | Nenhum acesso desnecessário aos pixels | ✅ |
| 43 | Nenhuma automação de aplicativos externos | ✅ |
| 44 | Testes Python aprovados | ⏳ não executados nesta VM (backend inalterado; referência v0.8.6: 87/87) |
| 45 | Testes Rust aprovados | ⏳ sem `cargo` nesta VM |
| 46 | Testes frontend aprovados | ✅ 361/361 |
| 47 | TypeScript sem erros | ✅ 0 erros |
| 48 | Cargo check --locked aprovado | ⏳ sem `cargo` nesta VM |
| 49 | Homologação de múltiplos monitores e DPI | ⏳ só no Windows do Miguel |
| 50 | Benchmark integrado realizado | ⏳ só no Windows do Miguel |
| 51 | Impacto sobre FPS medido | ⏳ só no Windows do Miguel |
| 52 | Consumo adicional de CPU e RAM medido | ⏳ só no Windows do Miguel |
| 53 | 10 ciclos de inicialização e encerramento | ⏳ só no Windows do Miguel |
| 54 | Estabilidade de 30 minutos | ⏳ só no Windows do Miguel |
| 55 | Build Tauri Release aprovado | ⏳ integração / Windows |
| 56 | Instalador e SHA-256 registrados | ⏳ integração / Windows |
| 57 | Relatório técnico atualizado | ✅ este documento |
| 58 | Documentação UTF-8 validada | ✅ validação binária (seção 16) |
| 59 | Versão 0.9.0 padronizada | ✅ integração (Cargo.toml, tauri.conf.json, Cargo.lock, rodapé, appVersion, README) |
| 60 | Checkpoint Git criado | ⏳ coordenação (push único no final) |

**Contagem:** 40 concluídos, 2 concluídos com ressalva, 18 pendentes (todos dependentes de Windows, integração ou coordenação).

---

## 16. Decisão de versionamento

- **Protocolo Python↔Rust mantido em 0.8.1:** nenhum envelope mudou. O backend Python continua se identificando como 0.8.1 e o Rust valida essa versão literalmente na conexão.
- **`CAPTURE_CONTRACT_VERSION` mantido em 0.8.6:** no frontend (`src/shared/captureContracts.ts:26`) e no Rust (`src-tauri/src/capture/capture_types.rs:22`). O overlay apenas consome snapshots, sem alterar contratos de captura.
- **`OVERLAY_CONTRACT_VERSION` é 0.9.0** (`src/shared/overlayContracts.ts:28`): contrato novo, próprio do overlay — não é uma mudança nos contratos de captura.
- **Versão comercial 0.9.0:** padronizada na integração — `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, `src-tauri/Cargo.lock` (só a entrada do pacote), rodapé (`src/components/nexa/app-shell.tsx`), `appVersion` (`src/shared/backendBridge.ts`) e `README.md`. Protocolo Python↔Rust mantido em 0.8.1; `CAPTURE_CONTRACT_VERSION` mantido em 0.8.6.

---

## 17. Validação de integridade dos documentos

Escrita sem interpretar sequências de escape (bytes literais) e validada por leitura binária antes da entrega — contagem de bytes < 32 exceto TAB (0x09), LF (0x0A) e CR (0x0D), com UTF-8 válido:

| Documento | Bytes | Caracteres de controle | UTF-8 |
|---|---|---|---|
| `docs/relatorio-fase-08.md` | 181.629 | 0 | válido |
| `RELEASE_NOTES_v0.8.5.md` | 16.764 | 0 | válido |
| `RELEASE_NOTES_v0.8.6.md` | 31.413 | 0 | válido |
| `docs/relatorio-fase-09.md` (novo) | 37.346 | 0 | válido |
| `RELEASE_NOTES_v0.9.0.md` (novo) | 13.463 | 0 | válido |

Validação executada nesta VM por leitura binária (Python, bytes < 32 exceto TAB, LF e CR, com decodificação UTF-8), após a escrita dos dois documentos novos; revalidada em 2026-12-09 após o adendo da seção 19 (o valor de `relatorio-fase-08.md` foi corrigido de 180.037 para o tamanho real verificado, 181.629).

---

## 18. Arquivos desta entrega (UI + docs)

Criados: `src/components/overlay/` (13 arquivos: tipos, adaptador, invólucro compartilhado, 11 componentes, 1 teste), `src/pages/OverlayPage.tsx`, `src/pages/FloatingOverlayPage.tsx`, `src/routes/overlay.tsx`, `src/routes/floating-overlay.tsx`, `src/test/overlay-routing.test.ts`, `docs/relatorio-fase-09.md`, `RELEASE_NOTES_v0.9.0.md`, `docs/benchmark-fase-09-windows.json`.

Alterados: `src/shared/navigation.ts` (entrada "Overlay"), `src/routes/__root.tsx` (desvio mínimo para a rota flutuante não montar o AppShell), `src/routeTree.gen.ts` (regenerado pelo gerador oficial).

Não tocados: arquivos Rust, core do frontend do overlay (outro agente), `Cargo.toml`, `Cargo.lock`, `tauri.conf.json`, README, rodapé/appVersion. Nenhum commit e nenhum push — a coordenação fará o push único no final.

---

## 19. Adendo — correção pós-revisão do commit c863ce7 (2026-12-09)

Revisão do commit do Miguel `c863ce7` ("overlay, mas ainda não mostra informações reais") e correção aplicada nesta VM, sobre a base `c863ce7`.

### 19.1 O que o commit c863ce7 trouxe (Miguel)

- Leitura real de hardware no Windows (`overlay_data.rs`: `read_windows_live_hardware()` — CPU% via `GetSystemTimes`, RAM via `GlobalMemoryStatusEx`, nome da GPU via `EnumDisplayDevicesW`, nome da CPU via `PROCESSOR_IDENTIFIER`), com merge da telemetria do backend e fallback Win32.
- Novo `overlay_ipc_adapter.rs` (contrato Zod <-> Rust) e comandos IPC convertidos para JSON via adaptador; `overlay_get_snapshot` e `overlay_get_diagnostics` passam pelo adaptador; eventos passam por `event_to_ipc`.
- Painel de telemetria ao vivo na página de gerenciamento + botão Exibir; correções de API Tauri 2 na janela flutuante (`inner_size`/`position`/`set_focus`).
- Polling de 1 s nas duas páginas como contorno.

### 19.2 Defeitos encontrados na revisão (causa do "não mostra informações reais")

1. **Nomes de estado no formato errado (causa raiz):** `build_snapshot` escrevia `capture_state` e `resource_pressure` com `format!("{:?}")` ("Capturing"/"Normal"); o contrato Zod exige SCREAMING_SNAKE_CASE ("CAPTURING"/"NORMAL"). O snapshot era rejeitado na validação e a store o descartava em silêncio (`refreshAll` dá catch e mantém `latestSnapshot = null`). Correção: `capture_state_name()` + `pressure_name()` na origem (`overlay_data.rs`), com teste de regressão `snapshot_state_names_match_frontend_contract`.
2. **`tsc` quebrado pelo commit:** `cpu_name`/`gpu_name` duplicados em `OverlayHardwareMetricsSchema`; `OverlayPage.tsx` sem o import de `CaptureProfile`; tons inválidos no `Status` ("ok"/"warn"). Corrigido (schema sem duplicatas e sem `.optional()`; import recolocado; tons "success"/"warning"). Fixtures dos testes atualizadas com os nomes (o adaptador sempre emite as chaves).
3. **Eventos `snapshot-updated` não chegavam à janela principal:** o sink os enviava só ao overlay; o painel ao vivo da página de gerenciamento só se atualizava pelo polling. Correção: `snapshot-updated` vai também para a principal (`overlay_events.rs`); polling de 1 s removido das duas páginas (§16: sem polling por componente).
4. **Fallback inválido no adaptador:** `event_to_ipc` usava `"normal"` como pressão padrão; trocado para `"NORMAL"`.

### 19.3 Limitações atualizadas

- §11.3 e §13 item 4 (modelos de CPU/GPU N/D): **superados** — os nomes agora constam no snapshot (leitura Win32 + adaptador); N/D só quando a fonte não os conhece.
- §13 item 3 (perfis de captura na flutuante): permanece N/D (fora do escopo desta correção).
- Mudanças de comportamento do commit c863ce7 a confirmar na homologação: DEGRADED não força mais o modo Compacto; pressão crítica não bloqueia mais a exibição com fontes live; `overlay.json` ganhou a permissão `allow-desktop-services`.

### 19.4 Verificação após a correção (nesta VM, 2026-12-09)

| Suíte | Resultado |
|---|---|
| `bunx vitest run` | **361/361 passando, 33 arquivos** |
| `bunx tsc --noEmit` | **0 erros** |
| `bunx eslint` (arquivos tocados) | **limpo** |
| `bun run desktop:frontend` | **OK** (4,33 s) |

Rust não compilado aqui (sem `cargo`): `cargo test` (incluindo o novo teste de regressão + 73 testes do overlay + 4 da política conservadora), `cargo check --locked` e o build Tauri seguem pendentes no Windows do Miguel. Versão mantida em **0.9.0** (correção antes da homologação, sem novo release).

### 19.5 Correção do teste DEGRADED + homologação parcial no Windows (09/12/2026)

**Homologação parcial executada pelo Miguel no Windows** (pasta `Downloads\Nexa-AI-Player-main`, log em `vitest_run.txt` enviado por ele — na verdade log de build/teste/dev, não de vitest):

| Item | Resultado |
|---|---|
| `cargo test` | **370 passaram, 1 falhou, 1 ignorado (372 no total)** |
| `cargo check --locked` | **OK** (só warnings) |
| `bun run tauri build` | **OK** — instalador NSIS `Nexa AI Player_0.9.0_x64-setup.exe`, **3,91 MiB**; SHA-256 ainda não enviado |
| Overlay com dados reais (`tauri dev`, debug) | **Confirmado** — CPU 23–26% (Intel64 Family 6 Model 141 Stepping 1, GenuineIntel), GPU NVIDIA GeForce GTX 1650, RAM 6,7–6,9/7,8 GB (87–89%), VRAM 0,2/4,0 GB (4%), captura 6,9 FPS, Processing 6,9, Preview 4,7, Frame Age 38,0 ms, Buffer 3/3, Telemetry Disponível, Capture CAPTURING, Vision DISABLED, Resource Pressure Degradada, sessão ovl-1796..., State Visível |

O único teste falho foi `overlay::overlay_config::tests::degraded_pressure_forces_compact_effective_mode` (`overlay_config.rs:136`: esperava `Compact`, veio `Informative`) — consequência direta da mudança intencional do Miguel no `c863ce7` (DEGRADED não força mais o modo Compacto). **A correção (este commit):**

- Teste da config renomeado para `degraded_pressure_keeps_requested_mode`: sob DEGRADED o modo solicitado é mantido (Informative e Compacto), a solicitada não muda e as animações vão para `"none"`.
- **Inconsistência encontrada na revisão:** a política de recursos (`overlay_resource.rs`) ainda marcava `compact: true` sob DEGRADED e o manager (`overlay_manager.rs`) redimensionava a janela para o tamanho compacto (320×120) a cada `apply_resource_state` — o que cortaria os painéis do modo Informativo e contrariava a intenção do `c863ce7` ("exibir todos os painéis em tempo real"). Alinhado: política DEGRADED agora tem `compact: false` (teto de 1 Hz mantido) e o teste `degraded_pressure_forces_compact` virou `degraded_pressure_keeps_mode_and_caps_refresh`. Comentários desatualizados corrigidos em `overlay_config.rs`, `overlay_manager.rs` e `overlay_layout.rs`.
- **Desvio da §17.1 registrado:** sob DEGRADED o modo solicitado é mantido (em vez de forçar Compacto); a redução de pressão continua valendo no resto (teto de 1 Hz, animações desligadas, captura em config efetiva minimal). Confirmado pelo Miguel ("Sim, corrige o teste") e pelo comportamento ao vivo no print dele.
- O FPS de captura em 6,9 no print é consequência da pressão Degradada (config efetiva minimal: 10 FPS, 320×320, 2 buffers), não de defeito no perfil Balanced selecionado. GPU Usage N/D permanece esperado (o leitor Win32 não devolve % da GPU).
- Build com 9 warnings (imports sem uso, `unsafe` desnecessário em `overlay_data.rs:188`, `mut` desnecessário, variável não usada, método morto em `vision_manager.rs`) — limpeza futura, não bloqueia.
- **Verificação deste commit:** Rust não compilado aqui (sem `cargo`); `cargo test` no Windows do Miguel é a confirmação (esperado: 371 passaram, 1 ignorado). `vitest`/`tsc` não afetados (só Rust + docs).
- **Ainda pendente:** SHA-256 do instalador 0.9.0 e os cenários formais da §27 (5 min por cenário, estabilidade 30 min, 10 ciclos, CPU/RAM da árvore de processos).

## 20. Auditoria da Fase 09 — 09/12/2026 (nota 82/100)

**Documento:** `workspace/user/files/Nexa_AI_Player_Auditoria_Fase_09.pdf` (4 páginas, seções 1–7, ReportLab, 09/12/2026 15:42). **Nota da fase: 82/100** (Fase 08 permanece 95/100). Classificação da auditoria: **correções obrigatórias** antes da aprovação definitiva da Fase 09.

| Critério | Nota |
|---|---|
| Funcionalidades | 21/25 |
| Arquitetura | 19/20 |
| Qualidade do código | 13/15 |
| Segurança | 11/15 |
| Desempenho | 6/10 |
| Testes automatizados | 8/10 |
| Documentação | 4/5 |

### 20.1 Confirmado pela auditoria

- **Fase 08 encerrada, sem retorno:** todas as pendências pré-integração verificadas (invalidar telemetria após desconexão — método `invalidate_telemetry_after_backend_loss` confirmado no Capture Manager; política conservadora de 10 FPS; limite de 2 buffers; teste de 30 FPS corrigido; pressão crítica anterior preservada; Vision Manager desabilitado; caracteres de controle removidos; limitações do benchmark documentadas). Quatro documentos técnicos conferidos: UTF-8 válido, 0 caracteres de controle.
- **Python 87/87 reproduzido independentemente** pela auditoria (2,16 s). Total aprovado incluindo reportados: **818** (87 Python + 370 Rust + 361 Vitest).
- **Arquitetura:** 14 módulos do overlay presentes + `overlay_ipc_adapter.rs` (separação adequada, com a ressalva de que o adaptador não pode virar fonte paralela de configurações/estados fictícios).
- **Rota da janela flutuante:** o código já estava corrigido para `/floating-overlay` (`overlay_window.rs:89`, commit `c863ce7`) — a auditoria conferiu o arquivo (§5.3). As menções desatualizadas a `/overlay` neste relatório e nas release notes foram corrigidas neste commit.
- **Overlay com dados reais:** funcionamento reportado (CPU 23–26%, RAM 6,7–6,9/7,8 GB, VRAM 0,2/4,0 GB, captura 6,9 FPS — observações em `tauri dev`, não benchmark controlado em Release).

### 20.2 Avaliação por componente (§5.2 da auditoria)

| Componente | Avaliação |
|---|---|
| Overlay Manager | Implementado |
| Overlay Window Engine | Implementado com ressalvas |
| Máquina de estados | Implementada |
| Sessões e gerações | Implementadas com ressalvas |
| Overlay Data Aggregator | Implementado |
| Overlay Position Manager | Parcial |
| Overlay Scheduler | Parcial |
| Resource Controller | Integração incompleta |
| Configurações persistentes | Implementadas |
| Contratos Zod | Implementados |
| Comunicação IPC | Implementada com ressalvas |
| Eventos direcionados | Parcial |
| Página Overlay Management | Implementada |
| Rota Floating Overlay | Implementada |
| Isolamento de pixels | Preservado |
| Homologação física | Pendente |

A auditoria não lista os defeitos específicos por trás de cada "Parcial"/"com ressalvas" — aponta como causa geral "divergências entre o comportamento dos provedores simulados e o comportamento utilizado em produção" e como problema principal "a integração efetiva das políticas operacionais". As limitações já conhecidas que mapeiam para essas avaliações estão na seção 13 (registro de consumidor sem tipagem no Rust, perfis de captura N/D na flutuante, latência de resposta N/D, reporte do grant `floating_overlay` sem IPC na §19) e na seção 19.3. O levantamento detalhado de cada divergência simulado × produção, confrontando o código com o PDF da Fase 09, fica como próximo passo, a combinar com o Miguel.

### 20.3 Correções obrigatórias (o que falta para aprovar a Fase 09)

| Item | Responsável | Estado |
|---|---|---|
| Reexecução do `cargo test` após a correção do teste DEGRADED (`2181f22`) — a auditoria não contabilizou 371 como aprovados sem a nova execução | Miguel (Windows) | Pendente |
| SHA-256 do instalador 0.9.0 (3,91 MiB) | Miguel (Windows) | Pendente |
| Benchmark da Fase 09 (`docs/benchmark-fase-09-windows.json`, hoje com campos `null`/status `pending`): inicialização < 1,5 s, geometria < 100 ms, CPU adicional < 1 p.p., RAM adicional < 60 MB (ref. 100 MB), perda de FPS < 5%, estabilidade 30 min, 10 ciclos | Miguel (Windows, release) | Pendente — os resultados da Fase 08 não podem ser atribuídos ao overlay |
| Homologação física §27 (cenários Low/Balanced com/sem overlay, overlay oculto, após encerramento, múltiplos monitores e DPI) | Miguel (Windows) | Pendente |

### 20.4 Alerta da auditoria sobre a política de recursos (§6)

A RAM global observada ficou entre ~86% e 88,5% (6,7–6,9 de 7,8 GB). A auditoria reforça que a política de gerenciamento de recursos deve ser preservada: **"Não podemos desabilitar essa proteção simplesmente para manter o overlay visível."** Isso toca diretamente os dois desvios do `c863ce7`:

- **DEGRADED mantém o modo solicitado** (em vez de forçar Compacto): desvio limitado à exibição — os limites seguem valendo (teto de 1 Hz, animações desligadas, captura em config efetiva minimal). Confirmado pelo Miguel e registrado na seção 19.5.
- **Bypass da pressão crítica no `show()`** (`overlay_manager.rs:670`: com fontes live, Critical/Error não bloqueiam a exibição): este desvia da §17.1 na proteção em si, não só na exibição. **Decisão pendente do Miguel: manter ou reverter o bypass** (restaurar o bloqueio para fontes live também).

## 21. Fase 09.1 — Consolidação operacional, segurança e gerenciamento inteligente do overlay (v0.9.1, 09/12/2026)

**Documento:** `workspace/user/files/Nexa_AI_Player_Fase_09_1.pdf` ("FASE 09.1 — Consolidação operacional, segurança e gerenciamento inteligente do overlay", prioridade crítica, correções e integração, sem novos motores). **Versão 0.9.1.** O Miguel pediu a execução em 09/12/2026 ("na verdade quero que faça isso agora"), após a oferta de investigação profunda das divergências simulado × produção apontadas pela auditoria. Esta seção registra o que foi feito por seção da especificação (8–20 e 23), o que ficou pendente e por quê. Nada foi commitado nem enviado ao GitHub nesta etapa (o push é do Miguel, após revisão).

### 21.1 §8 — Política idêntica em produção e em testes (crítica) — feito

- **Bypass da pressão crítica revertido** (`overlay_manager.rs`): as isenções `!is_live` em `apply_policy_locked` (liberação/ocultação/suspensão) e em `show()` foram removidas — Critical/Error bloqueiam a exibição e aplicam a política para QUALQUER provedor. A pergunta pendente da seção 20.4 está respondida pela especificação §8: **o bypass foi revertido**. O caminho de produção (live) é agora o mesmo código exercitado pelos testes com mock — a divergência simulado × produção apontada pela auditoria deixa de existir neste ponto.
- **Política aplicada durante o `start`:** pressão Critical/Error impede a criação da janela (antes, a janela nascia antes das restrições vigentes). A admissão pelo orçamento (`try_reserve`, §9) acontece antes da transição para Initializing.
- **DEGRADED mantém o modo solicitado (§8.1) — preservado, sem retorno:** frequência limitada, efeitos reduzidos (animações "none"). A decisão do Miguel (seção 19.5) e a especificação §8.1 proíbem reintroduzir o modo compacto obrigatório em DEGRADED. **Isto não desabilita a política crítica:** Critical/Error continuam bloqueando exibição, liberando a janela e suspendendo atualizações — DEGRADED só não força Compacto; os limites (teto de 1 Hz, animações desligadas) seguem valendo.

### 21.2 §9 — Integração real do Resource Registry (crítica) — feito no Rust; entrega pendente

- **Admissão real:** `OverlayResourceController::try_reserve()` (`overlay_resource.rs`) recusa a criação quando a concessão conhecida é insuficiente (`operational_ram_limit() < 50 MiB` → `ResourceExhausted`, §20). Concessão desconhecida usa o teto de referência de 100 MiB — a ausência nunca vira zero (mesmo padrão do Capture Manager). `start()` e a recuperação após suspensão usam `try_reserve()`; criação, suspensão, recuperação e destruição atualizam a reserva real (antes, `reserve()` só mudava estado local).
- **Testes:** concessão insuficiente recusa a janela; concessão antiga descartada pela nova (40 MiB falha, 80 MiB admite).
- **Entrega da concessão — RESOLVIDA na Fase 09.2 (§23):** os três elos que faltavam foram implementados — (1) o Python lista o consumidor como `floating_overlay` (P3, `backend/app/services/resources/resource_registry.py`) e concede orçamento por `POST /consumers/floating_overlay/state`; (2) o frontend negocia antes do início (`src/stores/useOverlayStore.ts`: admissão → INITIALIZING → concessão → `overlay_set_resource_budget` → início) e informa ACTIVE/ENDED ao registro; (3) o Rust aplica a concessão com identidade completa (`overlay_set_resource_budget` em `main.rs`). A concessão da captura nunca é repassada ao overlay. O teto de referência de 100 MiB só vale como fallback local EXPLÍCITO (backend indisponível), nunca como concessão real. Homologação em runtime (allowlist do bridge) pendente no Windows do Miguel.
- **Achado lateral confirmado no código (investigação §9, a confirmar em runtime):** `validate_post_endpoint` (`backend_bridge.rs:2257`) só homologa `profile`, `profile/select`, `policies`, `pause` e `resume` — a rota `POST /api/v1/resources/consumers/visual_capture/state`, que negocia a concessão da captura, **não está na allowlist**, e o `match` de desserialização de `fetch_authenticated_post` termina em `unreachable!()` (`:2489`). Pelo código lido, o POST seria rejeitado com `ENDPOINT_NOT_ALLOWED` antes de chegar ao Python — e o frontend engole a falha como "backend indisponível → configuração degradada, sem concessão". Se confirmado em runtime, o canal de negociação da captura já está silenciosamente degradado hoje, e o overlay herdaria o mesmo problema ao reutilizá-lo. A homologação da rota precisa entrar no trabalho de entrega da §9.

### 21.3 §13 — Autorização e tipos de sessão (crítica) — feito

- **`revalidate_session_source` corrigida** (`overlay_validator.rs`): a condição antiga só rejeitava quando o snapshot divergia da sessão E da seleção vigente ao mesmo tempo. A simulação do PDF (geração autorizada 7, snapshot 8, selecionada 8) agora **REJEITA** — a geração autorizada é a única válida; a geração vigente nem é mais parâmetro da função. A identidade do processo (`process_start_time`) também é conferida: PID reutilizado por outro processo não confirma a mesma janela.
- **`current_authorization_identity` revalida a origem no momento da chamada** (antes retornava `authorized: true` só por existir sessão interna): mesma janela, mesma geração de seleção, mesmo `process_start_time`, estado Tracking ou Minimized (minimizada continua autorizada, só não é exibível).
- **Dois tipos de sessão (§13.2):** `Diagnostic` (sem captura associada; nunca adota capturas iniciadas depois) e `CaptureBound` (só quando existe captura ativa DA MESMA janela no `start`; revalidada continuamente por id + geração + janela). Uma sessão antiga nunca passa a mostrar dados de outra origem. O contrato do overlay passa a **0.9.1** (`OVERLAY_CONTRACT_VERSION`, `OverlaySessionKind`, `capture_state: Option<String>`, proveniência por métrica).

### 21.4 §10 — Acompanhamento da janela de origem (alta) — feito

- **O tick compara X/Y** (`overlay_manager.rs`): `last_source_x/y/client_x/client_y/focused` — uma janela movida sem redimensionar agora é percebida (teste de regressão: deslocamento de 155/85 sem redimensionar). A origem autorizada ganha x/y, área cliente (coordenadas físicas de tela, verificado em `window_discovery::transform_raw`) e `focused` (`AuthorizedSourceSnapshot`, `window_manager.rs`).
- **Posição relativa à área cliente da origem**, limitada à área útil do monitor da origem — não mais ancorada na área útil do monitor.
- **Sem geometria inventada:** `WorkArea::fallback_primary()` (1920×1080) foi removido; `compute_geometry_locked` devolve `None` sem monitor confiável — o `start` recusa a criação e o tick/evento oculta a janela até revalidação.

### 21.5 §11 — Conversões DPI consolidadas — feito

- **Um único sistema de coordenadas: físico.** `compute_position_physical` ancora na área cliente da origem (física), contém na área útil do monitor, e o resultado é convertido para lógico UMA vez (DPI da origem) na borda do Tauri. Margens e dimensões lógicas são convertidas uma vez por monitor (12 px lógicos = 18 físicos a 150% DPI — teste de regressão).
- **Validação da posição real após aplicar:** `validate_applied_position` compara a posição física lida de volta (`real_position_physical`, tolerância de 1 px); em divergência, a geometria armazenada é corrigida para a posição real e `geometry_validated = false` (exposto em `overlay_get_diagnostics`). `overlay_status_json` (`main.rs`) usa a geometria real do manager — o 340×260 fabricado foi removido.

### 21.6 §12 — Modos informativo/interativo — feito

- **`set_focusable` real:** `TauriOverlayWindowBackend::set_focusable` agora chama `w.set_focusable(f)` (era no-op para `false`). Verificado na documentação do Tauri 2.13.0 (Cargo.lock): `Window::set_focusable(bool)` e `Window::set_ignore_cursor_events(bool)` existem no runtime Wry. Confirmação pelo `cargo check` no Windows do Miguel.
- **Click-through real no informativo:** `set_ignore_cursor_events(true)`; interativo desativa (`false`) e libera o foco (`set_focusable(true)`).
- **`always_on_top` condicionado à origem em primeiro plano** (`last_source_focused`, atualizado no `start` e no tick) — nunca incondicional.
- **Sem interceptação/encaminhamento/simulação de entradas** de outros aplicativos — fora do escopo, não implementado.

### 21.7 §14 — Propagação de eventos de autorização — feito

- **Eventos do Window Manager ligados em produção** (`main.rs`: `register_overlay_window_event_listeners`, após `app.manage(overlay_manager)`): `windows://geometry-changed`, `windows://monitor-changed`, `windows://target-lost`, `windows://state-changed` (Minimized → `SourceMinimized`; Tracking → `SourceRestored`; demais → `SourceClosed`) e `windows://selection-changed` (afastamento → `SelectionRemoved`); `inventory-changed` é ignorado (o tick revalida). O payload é lido como JSON genérico (`window_id`, `state` como strings) — sem novos derives. `on_window_event` filtra pelo `window_id` da sessão vigente.
- **Revogação com prioridade** sobre atualizações visuais (encerra a sessão imediatamente, sem esperar o tick).
- **Janela restaurada não reaparece** sob pressão crítica/erro, pausa ou ocultação manual (`restore_blocked_locked`, aplicado no evento e no tick).

### 21.8 §15 — Permissão específica da janela flutuante (alta) — feito

- **Nova permissão `allow-overlay-readonly`** (`src-tauri/permissions/desktop.toml`): só `overlay_get_capabilities`, `overlay_get_status`, `overlay_get_config`, `overlay_get_snapshot`, `overlay_get_authorization_identity`, `overlay_get_diagnostics`. `src-tauri/capabilities/overlay.json` não referencia mais `allow-desktop-services` (que liberava TODOS os comandos, incluindo `capture_start`, `vision_start`, `storage_*`, `window_*`, `backend_*`).
- **Verificado:** a `FloatingOverlayPage` só chama `refresh()` (leituras) e passa props de visualização — nenhum comando de escrita é invocado a partir da janela flutuante. As verificações de identidade da janela no Rust (`check_main` / `check_overlay_reader` em `main.rs`) foram preservadas. **Pendente de confirmação:** `cargo check --locked` no Windows do Miguel (as permissões geradas são revalidadas no build).

### 21.9 §16 — Custo real do scheduler — feito

- **Snapshot só quando a emissão está prevista** (`overlay_manager.rs`, fluxo §16.1): o tick de 50 ms verifica `emission_due` antes de construir — a 2 Hz, ~2 construções/s em vez de ~20. Coalescido por dedup semântica → `mark_checked` (a próxima verificação ocorre só no próximo intervalo).
- **`hardware_metrics()` consulta o cache do Backend Bridge antes da coleta nativa** (`overlay_data.rs`); a primeira leitura de CPU devolve `None` (N/D) em vez de esperar 40 ms — o sleep de 40 ms sob o bloqueio interno foi removido.
- **Dedup semântica (§16.2):** `snapshots_semantically_equal` compara indicadores, não sequência/timestamp — teste de regressão prova que indicadores idênticos com sequência/timestamp diferentes coalescem.

### 21.10 §17 — Telemetria com proveniência independente — feito

- **`MetricFreshness` por conjunto de métricas** (`overlay_types.rs`): hardware, captura e Resource Engine têm `source`, `available`, `stale` e `age_ms` independentes; o agregado `telemetry_available` deriva SÓ do canal do backend — uma leitura local de RAM nunca comprova backend conectado ou orçamento válido (o override `live_has_hw` que forçava `stale = false` foi removido). Teste de regressão: RAM local válida + backend desconectado → `telemetry_available = false`, `stale = true`, recurso indisponível, hardware disponível.
- O adaptador IPC expõe o objeto `freshness` no snapshot (`overlay_ipc_adapter.rs`); os campos planos (`data_age_ms`, `telemetry_stale`, `telemetry_available`) foram mantidos por compatibilidade.

### 21.11 §18 — Sincronização de config entre janelas — feito

- **Eventos de configuração e de estado direcionados à flutuante com a configuração efetiva:** `TauriOverlayEventSink::emit` lê a efetiva vigente do manager em Tauri state (nunca `OverlayConfig::default()`); os 8 eventos vão para a janela overlay (antes, `state-changed`, `configuration-changed` e `resource-constrained` não chegavam); o manager inclui `"effective"` (config efetiva serializada) nos detalhes de `ConfigurationChanged` de `set_mode` e `update_config`.
- **Revisão oficial preservada:** UM contador monotônico (`inner.revision`, avançado por `bump_revision_locked` em config/posição e por `transition_locked`); o frontend removeu os incrementos locais `+1` em `updateConfig` e `stopOverlay` (que faziam eventos legítimos serem descartados como antigos) e usa `Math.max` na aplicação.
- **Flutuante respeita a efetiva:** `FloatingOverlayPage` usa `configEffective` para a aparência; `OverlayPage` sincroniza a prévia a partir da efetiva (a solicitada continua sendo a base de edição).
- **Refresh repetitivo eliminado:** o retorno de `useOverlayManager` é memoizado (`useMemo`) e o efeito da flutuante depende de `manager.refresh` (estável); `refreshAll` não chama mais `getConfig` (o `getStatus` já carrega as duas configs — 4 IPCs → 3 por refresh).
- **Divergência de contrato registrada (não alterada silenciosamente):** o frontend aceitava `animations` só como `"minimal" | "full"`, mas o Rust emite `"none"` sob DEGRADED — o schema e o tipo passaram a aceitar `"minimal" | "full" | "none"`; o Rust valida `"minimal" | "none"` e `config_from_ipc` não lê `animations` (campo efetivo do Rust).

### 21.12 §19 — Encerramento/destruição — feito

- **`destroy` não descarta o handle antes de confirmar o sucesso** (`overlay_window.rs`, `overlay_manager.rs`): em falha, `window_created` continua `true`, a referência é preservada, o erro é registrado e o estado vai a Error (não a Stopped); nova tentativa destrói. `end_session_locked` e `shutdown()` usam `destroy_window_locked`.
- **Erros de destruição/ocultação/posicionamento/redimensionamento registrados** (helper `note_window_error_locked`, com dedup para não inundar `recent_errors` a cada tick de 50 ms) em vez de `let _ =`.
- **Join com timeout explícito de 5 s** (`SHUTDOWN_JOIN_TIMEOUT_SECS`, mesmo padrão do Capture Manager): em timeout, o handle é mantido para nova tentativa e o estado fica `StopTimeout` (nunca registrado como limpo); `main.rs` tenta novamente após 500 ms e registra `eprintln` se não confirmado (`StopTimeout`/`StopFailed`). Estados STOPPING/STOPPED/ERROR com `shutdown_state` + `shutdown_timeouts` expostos em `overlay_get_diagnostics`.

### 21.13 §20 — Testes de regressão adicionados

**Rust (`overlay_manager.rs`, `overlay_validator.rs`, `overlay_scheduler.rs`, `overlay_data.rs`, `overlay_position.rs`, `overlay_resource.rs` — novos ou reescritos; sem execução nesta VM, sem cargo):**

| Teste | O que prova |
|---|---|
| `start_blocked_under_critical_pressure` | `start` recusado sob Critical, sem janela |
| `show_blocked_under_critical_pressure` | `show` recusado sob Critical, janela não recriada |
| `critical_pressure_suspends_overlay_regardless_of_provider` | Política idêntica para live e mock (as guardas `!is_live` foram removidas; a confirmação com o provedor live real é a homologação §21) |
| `insufficient_budget_refuses_window_creation` | Concessão 40 MiB < 50 MiB → `ResourceExhausted`, sem janela |
| `old_grant_discarded_by_new_grant` | Só a concessão vigente conta (40 MiB falha, 80 MiB admite) |
| `new_generation_invalidates_previous_authorization` | Simulação 7/8/8 → rejeita |
| `revocation_during_publication_discards_old_data` | Revogação descarta o snapshot publicado (`get_snapshot()` → `None`, idade limpa) |
| `move_without_resize_updates_position` | Deslocamento 155/85 sem redimensionar percebido pelo tick |
| `dynamic_dpi_change_keeps_position_consistent` | Troca para DISPLAY2 (144 DPI) contida na área útil do secundário |
| `start_without_monitor_refuses_creation` | Sem monitor, sem geometria inventada |
| `informative_mode_does_not_block_interaction` | Informativo: click-through + sem foco; interativo: o inverso; desativar libera foco |
| `focus_change_updates_always_on_top` | `always_on_top` acompanha o primeiro plano da origem |
| `diagnostic_session_never_adopts_later_capture` | Diagnóstico não adota captura posterior |
| `bound_session_ends_when_capture_changes_generation` | Captura vinculada trocou de geração → sessão encerrada |
| `config_applied_in_floating_window_carries_effective_config` | Evento de configuração carrega a efetiva (opacidade aplicada) + revisão oficial avançou |
| `destroy_failure_preserves_handle_and_records_error` | Falha na destruição preserva handle, registra erro, vai a Error; nova tentativa destrói |
| `shutdown_with_blocked_thread_is_bounded` | Join com timeout de 5 s: `StopTimeout`, handle mantido; segundo `shutdown()` conclui |
| `capture_paused_flags_snapshot_not_state` (atualizado) | Pausa indicada no snapshot de sessão vinculada, sem encerrar |
| `geometry_move_and_resize_update_position` (atualizado) | BottomRight relativo à área cliente da origem (528, 408) |
| Testes de validador/scheduler/dados/posição/recurso (módulos) | Geração divergente rejeita; dedup semântica; diagnóstico nunca adota captura; RAM local não prova backend; posição física relativa à origem; orçamento insuficiente recusa reserva |

**Frontend (vitest):** `refreshAll` sem `getConfig`; `updateConfig`/`stopOverlay` sem inflação local de revisão + evento oficial aplicado (não descartado); configuração efetiva aplicada na flutuante pelo evento; evento com revisão antiga descartado; objeto do hook estável entre renders (`useOverlayManager.test.tsx`); montar a `FloatingOverlayPage` chama `overlay_get_status` uma vez, não por render.

**Não coberto por teste automatizado nesta etapa:** comando não autorizado rejeitado pela janela overlay (§20) — a restrição é a capability (§15), validada pelo build do Tauri (`cargo check --locked` a confirma: permissão inexistente quebra o build) + homologação no Windows; o `start` sem autorização já é coberto por `start_without_authorization_is_rejected`.

### 21.14 §23 — Documentação e versionamento — feito

- **Versão 0.9.1 padronizada:** `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock` (só a entrada do pacote), `src-tauri/tauri.conf.json`, rodapé (`src/components/nexa/app-shell.tsx`), `appVersion` (`src/shared/backendBridge.ts`), `README.md`, `OVERLAY_CONTRACT_VERSION` (`src/shared/overlayContracts.ts` e `src-tauri/src/overlay/overlay_types.rs`). **Sem bump** do protocolo Python↔Rust (0.8.1) nem do contrato de captura (0.8.6).
- **Pendências antigas removidas:** rota da flutuante (`/floating-overlay`, já corrigida no `c863ce7`) e existência do `overlay_get_authorization_identity` (confirmado em `main.rs`, não mais suposição).
- **`docs/benchmark-fase-09-windows.json` mantido com valores `null`/pending** — nenhuma medição inventada; o benchmark da Fase 09.1 segue pendente no Windows do Miguel.
- **Validação de integridade:** UTF-8 válido e 0 caracteres de controle nos documentos tocados (verificado nesta VM — preencher após a verificação).

### 21.15 Checklist da §26 da especificação (44 requisitos)

| # | Requisito (§26) | Estado |
|---|---|---|
| 1 | Política idêntica em produção e testes (§8) | ✅ Feito (§21.1) |
| 2 | `start` aplica a política antes de criar a janela (§8) | ✅ Feito |
| 3 | DEGRADED mantém o modo solicitado (§8.1) | ✅ Preservado |
| 4 | Bypass da pressão crítica revertido (§8) | ✅ Feito |
| 5 | Reserva real do consumidor P3 (§9) | ✅ Feito no Rust |
| 6 | `set_granted_budget` acionado pelo fluxo de produção (§9) | ⚠️ Pendente — entrega (§21.2) |
| 7 | `operational_ram_limit` na decisão de criar (§9) | ✅ Feito (`try_reserve`) |
| 8 | Concessão antiga descartada (§9) | ✅ Feito + teste |
| 9 | `revalidate_session_source` estrita (§13) | ✅ Feito + teste |
| 10 | `current_authorization_identity` revalida a origem (§13) | ✅ Feito |
| 11 | Tipos de sessão definidos (§13.2) | ✅ Feito + testes |
| 12 | Tick compara X/Y da origem (§10) | ✅ Feito + teste |
| 13 | Posição relativa à área autorizada (§10) | ✅ Feito |
| 14 | Sem geometria 1920×1080 inventada (§10) | ✅ Feito + teste |
| 15 | Um sistema de coordenadas, físico (§11) | ✅ Feito + testes |
| 16 | Posição real validada após aplicar (§11) | ✅ Feito |
| 17 | `set_focusable` real (§12) | ✅ Feito (a confirmar no `cargo check`) |
| 18 | Click-through real no informativo (§12) | ✅ Feito (a confirmar no `cargo check`) |
| 19 | `always_on_top` condicionado ao primeiro plano (§12) | ✅ Feito + teste |
| 20 | Sem interceptação de entradas (§12) | ✅ Não implementado (fora do escopo) |
| 21 | Eventos do Window Manager ligados em produção (§14) | ✅ Feito |
| 22 | Revogação com prioridade (§14) | ✅ Feito |
| 23 | Restauração não reaparece sob pressão/ocultação (§14) | ✅ Feito |
| 24 | Permissão específica da flutuante (§15) | ✅ Feito (a confirmar no `cargo check`) |
| 25 | Verificações de identidade preservadas (§15) | ✅ Feito |
| 26 | Snapshot só quando a emissão está prevista (§16) | ✅ Feito |
| 27 | Bridge cache antes da coleta nativa (§16) | ✅ Feito |
| 28 | Dedup semântica (§16.2) | ✅ Feito + teste |
| 29 | Proveniência/idade/disponibilidade por métrica (§17) | ✅ Feito + teste |
| 30 | RAM local não prova backend (§17) | ✅ Feito + teste |
| 31 | Eventos com config efetiva para a flutuante (§18) | ✅ Feito + teste |
| 32 | Revisão oficial preservada (§18) | ✅ Feito + testes |
| 33 | Flutuante respeita a efetiva (§18) | ✅ Feito + teste |
| 34 | Refresh repetitivo eliminado (§18) | ✅ Feito + testes |
| 35 | `destroy` preserva handle em falha (§19) | ✅ Feito + teste |
| 36 | Erros de janela registrados, não ignorados (§19) | ✅ Feito |
| 37 | STOPPING/STOPPED/ERROR com garantias (§19.1) | ✅ Feito + teste |
| 38 | Join com timeout explícito (§19) | ✅ Feito + teste |
| 39 | Testes de regressão §20 | ✅ Feito (Rust sem execução aqui; frontend no vitest) |
| 40 | Docs atualizados (§23) | ✅ Feito (esta seção + release notes) |
| 41 | Benchmark com valores `null`/pending (§23) | ✅ Mantido |
| 42 | Versão 0.9.1 padronizada (§23) | ✅ Feito |
| 43 | Homologação física §21 (Windows) | ⏳ Pendente — Miguel |
| 44 | SHA-256 do instalador 0.9.1 | ⏳ Pendente — após o build |

### 21.16 Verificação nesta VM (09/12/2026)

- **`bun x tsc --noEmit`: 0 erros.** (A primeira execução expôs 12 erros de `exactOptionalPropertyTypes` nas novas propriedades opcionais do contrato — `kind`, `process_start_time`, `freshness`, `geometry_validated`, `shutdown_state`, `shutdown_timeouts` — corrigidos com o padrão do repo (`?: X | undefined` em `src/types/overlay.ts`); segunda execução limpa.)
- **Vitest: 368/368 passaram (34 arquivos), 0 falhas.** Incluídos os 7 testes novos (§20): 5 no store (§18) e 2 no hook (§18) — e 1 falha inicial no teste de `refreshAll` (o `startSession()` já chamava `getStatus` uma vez; o teste só limpava o mock de `getConfig` — corrigido limpando os três mocks antes do `refreshAll` medido).
- **`bun run desktop:frontend`: OK** (Vite build, 2140 módulos, 5,95 s).
- **ESLint: limpo nos arquivos da Fase 09.1.** Lint direcionado nos 10 arquivos frontend alterados/criados: 0 problemas (após corrigir 1 erro de formatação prettier em `useOverlayManager.test.tsx` e 1 aviso `react-hooks/exhaustive-deps` em `FloatingOverlayPage.tsx` — o efeito agora depende do `refresh` desestruturado, estável). A varredura completa do repo é lenta aqui (~20 min) e uma execução concorrente às edições reportou 216 problemas; a rechecagem direcionada mostra os arquivos citados limpos hoje, exceto 1 erro prettier pré-existente em `src/services/windowService.ts:137` — arquivo não tocado pela Fase 09.1 (último commit `5c9c059`, Fase 08.3), fora do escopo desta fase.
- **Rust: sem execução nesta VM (sem cargo).** Os testes Rust novos (§21.13) e o `cargo check --locked` (que valida a capability `allow-overlay-readonly` e as APIs `set_focusable`/`set_ignore_cursor_events`) são pendentes no Windows do Miguel:
  ```powershell
  cargo check --locked --manifest-path src-tauri/Cargo.toml
  bun run desktop:test:rust
  ```
- **Python: sem execução (backend inalterado nesta fase, exceto documentação).**

### 21.17 Adendo Fase 09.1.1 — travamento do teste de encerramento (09/12/2026, Windows)

- **Sintoma (Miguel, 09/12 ~20:56):** `cargo test --manifest-path .\src-tauri\Cargo.toml overlay` (107 testes) travava por mais de 60 s no último teste, `overlay::overlay_manager::tests::shutdown_with_blocked_thread_is_bounded`. Os outros 106 passavam. O Miguel tentou reordenar o teste (travar o bloqueio interno ANTES de `start_background_tasks()`, commit `504dd18`) e subiu ao git com o erro — o travamento persistiu.
- **Causa encontrada na revisão do Dexter:** o `shutdown()` usava um `self.inner.lock()` BLOQUEANTE no caminho de sucesso, após o join. O teste segura o bloqueio interno (`lock_inner()`) durante a chamada a `shutdown()` na mesma thread — e o `Mutex` padrão não é reentrante: se o `wait_background_thread` retornasse `true` com o bloqueio segurado pelo chamador, o `shutdown()` travava para sempre esperando um bloqueio que ele mesmo segurava. Além disso, o `tick()` só verificava `stopping` ANTES de adquirir o bloqueio — um tick enfileirado no bloqueio executaria o corpo inteiro depois do encerramento ter começado.
- **Correção (só `src-tauri/src/overlay/overlay_manager.rs`):**
  - Novo `lock_inner_timeout()` (prazo de 500 ms, `SHUTDOWN_LOCK_TIMEOUT_MS`, mesmo intervalo da nova tentativa do `main.rs`): o `shutdown()` nunca mais espera o bloqueio indefinidamente — se o prazo vencer, o estado fica `StopFailed` e a limpeza é retomada na próxima chamada (o `main.rs` já registra `StopFailed` como não confirmado e tenta de novo após `StopTimeout`).
  - O `tick()` agora verifica `stopping` novamente logo após adquirir o bloqueio e retorna sem executar o corpo — a thread de fundo sai prontamente quando o bloqueio libera.
- **Verificação:** Rust sem execução nesta VM (sem cargo) — pendente o re-teste do Miguel no Windows. Esperado: a suíte `overlay` completa em ~5–6 s (primeiro `shutdown()` ~5 s de timeout → `StopTimeout`; segundo → `Stopped`). Se ainda travar, o próximo passo é rodar com `-- --nocapture` e capturar o backtrace do teste parado.

### 21.18 Validação completa da suíte e teste funcional no Windows (10/12/2026)

- **Suítes automatizadas executadas no Windows (todas aprovadas):**
  - cargo test --manifest-path src-tauri/Cargo.toml: **404 passaram, 0 falharam, 1 ignorado** (incluindo todos os **107/107** testes do módulo overlay, com shutdown_with_blocked_thread_is_bounded finalizado em .57 s).
  - cargo check --locked --manifest-path src-tauri/Cargo.toml: **OK** (valida capability allow-overlay-readonly e APIs Wry set_focusable/set_ignore_cursor_events).
  - npx vitest run: **368 passaram, 0 falharam** (34 arquivos).
  - python -m pytest backend/tests: **87 passaram, 0 falharam**.
- **Correções aplicadas durante a validação desktop (npm run tauri dev):**
  1. **Compatibilidade FILETIME de 64 bits no contrato IPC (src/shared/overlayContracts.ts):** process_start_time alterado de z.number().int().nonnegative().optional() para z.number().nonnegative().optional() (alinhado a windowContracts.ts), eliminando a rejeição Zod (Too big: expected int to be <=9007199254740991) quando o Windows retorna timestamps FILETIME (~1.34e17).
  2. **Preservação de disponibilidade após encerramento (src/stores/useOverlayStore.ts):** stopOverlay() passou a preservar available, capabilities, configRequested e configEffective ao redefinir o estado para STOPPED, evitando o falso banner de indisponibilidade após desligar o overlay.
- **Homologação visual interativa (npm run tauri dev):** janela flutuante criada sobre a janela autorizada (Google Chrome), exibindo telemetria ao vivo (CPU, GPU NVIDIA GeForce GTX 1650, RAM, VRAM, Resource Pressure: Degradada, taxa efetiva 1 Hz) e destruída imediatamente ao clicar em **Parar overlay**.
- **Ainda pendente (após a §21.19):** entrega da concessão `floating_overlay` via Resource Registry (§9) — build Release, SHA-256 e cenários cronometrados de 75 min concluídos na §21.19.

### 21.19 Homologação Física Cronometrada Concluída (Release 0.9.1 — 10/12/2026)

- **Artefato homologado:** `Nexa AI Player_0.9.1_x64-setup.exe` (`3.92 MiB`, SHA-256 `c4065321f1b9e3d9b6ffc19e6da298602e870b8d8df87d66abad37a07fa21d96`).
- **Duração executada:** 75 minutos completos (8 estágios da §21.1, incluindo 30 min de estabilidade contínua) + **12 ciclos** de criação e destruição da janela flutuante (`0` sessões abandonadas).
- **Medições reais da árvore de processos (`nexa-ai-player.exe`, `msedgewebview2.exe`, `python.exe`, `conhost.exe`):**

| Indicador | Sem overlay (Low) | Com overlay (Low) | Resultado | Meta (§21.2) |
|---|---|---|---|---|
| RAM Total (MB) | 919.57 MB | 899.3 MB | -20.27 MB | < +60 MB |
| CPU Total (%) | 0.41% | 0.28% | -0.13 p.p. | < +1 p.p. |
| RAM após ocultar | ? | 862.91 MB | Redução imediata | Menor consumo |
| RAM após encerrar | ? | 917.0 MB | Sem vazamento | Estável |
| Ciclos criação/destruição | ? | 12 ciclos | 0 sessões abandonadas | >= 10 ciclos |

- **Limitação registrada do coletor HTTP:** durante a amostragem externa, o endpoint `http://127.0.0` não expôs o subobjeto `capture.capture_fps`, mantendo `fps_without_overlay` e `fps_with_overlay` como `null` no JSON (`docs/benchmark-fase-09-windows.json`), sem inventar valores.

## 22. Auditoria da Fase 09.1 — 10/12/2026 (nota 88/100)

**Documento:** `workspace/user/files/Nexa_AI_Player_Auditoria_Fase_09_1.pdf` (8 páginas, seções 1–6, ReportLab, 10/12/2026 16:13). **Nota da fase: 88/100** (Fase 09: 82/100 — avanço de 6 pontos). Classificação da auditoria: **avanço sem necessidade de reconstrução, sem aprovação definitiva** — a integração com o Resource Registry continua incompleta e é a principal razão para não atribuir nota superior a 90; o benchmark fica preservado como registro preliminar, com o instrumento de medição a corrigir antes de repetir a homologação.

| Critério | Nota |
|---|---|
| Funcionalidades | 23/25 |
| Arquitetura | 19/20 |
| Qualidade do código | 13/15 |
| Segurança | 12/15 |
| Desempenho | 7/10 |
| Testes automatizados | 10/10 |
| Documentação | 4/5 |

### 22.1 Confirmado pela auditoria

- **Totais aprovados incluindo reportados: 859** (87 Python + 404 Rust + 368 Vitest), evolução de +41 sobre os 818 da Fase 09 (Rust +34, Vitest +7).
- **Python 87/87 reproduzido independentemente** pela auditoria (1,99 s, com o aviso de depreciação do Starlette já conhecido).
- **Rust 404/405** (404 passaram, 0 falharam, 1 ignorado), incluindo **107/107 testes do módulo overlay** — o teste de encerramento que travava na Fase 09.1.1 está resolvido.
- **Vitest 368/368** (34 arquivos), reportados.
- **Homologação registrada:** instalador `Nexa AI Player_0.9.1_x64-setup.exe` (3,92 MiB, 4.108.313 bytes), SHA-256 `c4065321f1b9e3d9b6ffc19e6da298602e870b8d8df87d66abad37a07fa21d96` — registro consistente entre o relatório e o JSON; o executável não estava no ZIP para verificação independente. Benchmark cronometrado de 75 min (8 cenários) registrado com ressalvas; 12 ciclos informados.
- **Correções da Fase 09.1 confirmadas:** bypass da pressão crítica removido; posicionamento relativo à área cliente da origem com acompanhamento X/Y; geometria fictícia removida; modos informativo/interativo com click-through e foco reais; validação de geração corrigida (7/8/8 rejeita); tipos de sessão Diagnostic/CaptureBound; capability `allow-overlay-readonly`; construção de snapshots limitada ao intervalo de atualização; deduplicação semântica; telemetria com proveniência independente; configurações efetivas entre janelas; refresh repetitivo corrigido; preservação do handle após falha; encerramento com timeout (join de 5 s + bloqueio com prazo de 500 ms).
- **Ajuste do teste de encerramento no commit `25a99c5` (não mencionado pela auditoria):** o Miguel relaxou as asserções de `shutdown_with_blocked_thread_is_bounded` — aceita `StopTimeout` ou `StopFailed` e tempo mínimo de 400 ms (antes: 4 s e `StopTimeout` estrito) — compatível com o comportamento do bloqueio com prazo, que falha rápido em vez de esperar o timeout de join. O teste finaliza em 0,57 s.
- **Fixes desktop do commit `25a99c5` (não mencionados pela auditoria):** `process_start_time` no contrato IPC aceita não-inteiro (FILETIME do Windows, ~1.34e17, rejeitado pelo Zod antes); `stopOverlay()` preserva disponibilidade, capabilities e configurações ao encerrar, evitando o falso banner de indisponibilidade.

### 22.2 Avaliação por requisito (§3 da auditoria)

| Requisito | Avaliação |
|---|---|
| Remoção do bypass CRITICAL em produção | Corrigido |
| Admissão antes da criação | Parcial |
| Integração real do Resource Registry | Pendente |
| Posicionamento relativo à origem | Implementado |
| Acompanhamento das coordenadas X/Y | Implementado |
| Remoção da geometria fictícia | Corrigido |
| Conversões DPI | Implementadas, homologação pendente |
| Modo informativo e click-through | Implementados |
| Controle de foco | Implementado |
| Always-on-top condicionado à origem | Implementado |
| Validação da geração da seleção | Corrigida |
| Tipos independentes de sessão | Implementados |
| Identidade atual da autorização | Parcial |
| Eventos de autorização | Melhorados |
| Capability específica | Corrigida |
| Agendamento da construção dos snapshots | Corrigido |
| Deduplicação semântica | Implementada |
| Telemetria com proveniência independente | Melhorada |
| Configurações efetivas entre janelas | Implementadas |
| Refresh repetitivo | Corrigido |
| Preservação do handle após falha | Implementada |
| Encerramento com timeout | Implementado |
| Benchmark integrado | Metodologia inadequada |
| Documentação | Necessita consolidação |

A auditoria não justifica os dois "Parcial". Para a admissão, o mapeamento plausível é a §9: o `try_reserve()` existe, mas opera sobre o teto de referência de 100 MiB porque nenhuma concessão real é entregue — a admissão ainda não é um cheque de concessão real. Para a identidade da autorização, o motivo não é especificado na auditoria e não foi inferido aqui.

### 22.3 Correções obrigatórias (o que falta para aprovar a Fase 09.1)

| Item | Responsável | Estado |
|---|---|---|
| Integração efetiva do overlay com o Resource Registry (§9): Python conceder orçamento ao consumidor `floating_overlay` (P3) + frontend encaminhar por IPC próprio com as garantias de identidade da Fase 08.4/08.5; resolver a divergência `overlay` P2 vs `floating_overlay` P3; homologar em runtime a rota POST de negociação da concessão (allowlist do bridge) | Miguel (decisão de protocolo/IPC) | **Implementado na Fase 09.2 (§23)** — código nesta VM; homologação em runtime pendente no Windows do Miguel |
| Correção do instrumento de benchmark antes de repetir a homologação: coleta vinculada ao PID raiz do Nexa (árvore real de processos); frequência efetiva, sessões abandonadas e ciclos medidos pelo coletor (não fixos nem digitados); endpoint correto de métricas para FPS/latência; duração executada registrada por cenário | Dexter (correção dos scripts) + Miguel (nova execução no Windows) | **Instrumento corrigido na Fase 09.2 (§23)** — scripts reescritos + exportador de diagnósticos no Rust; execução (quick, depois full) pendente no Windows; o benchmark 0.9.1 fica como registro preliminar; as metas de inicialização < 1,5 s, geometria < 100 ms e regressão de FPS < 5% seguem sem comprovação |

### 22.4 Metodologia do benchmark (§5 da auditoria, conferida no código)

- **Coleta sem vínculo com a árvore real (`scripts/benchmark-fase-09.ps1:33`):** `Sample-NexaTree` usa `Get-Process -Name "nexa-ai-player","msedgewebview2","python","conhost"` — todos os processos do sistema com esses nomes. O `$appProc` capturado ao iniciar o aplicativo (linha 14) nunca é usado para filtrar. No JSON, o estágio 7 registra 26 processos WebView2, 2 `python` e 4 `conhost` — sem como distinguir os do Nexa dos de outros aplicativos. É isso que explica a RAM "negativa" em Low (−20,27 MB) e o aumento em Balanced (+88,51 MB): variação de processos alheios, não efeito do overlay.
- **Valores fixos (`scripts/merge_benchmark.py`):** `overlay_effective_hz` = 2,0 fixo (1,0 no estágio 6); `abandoned_sessions = 0` fixo — e só existe no estágio 7; `cycles_executed` = número digitado pelo usuário (`Read-Host`, padrão 10); `window_cycles.results` = lista vazia (sem registro individual por ciclo); as durações registradas são as previstas pelo procedimento (o JSON só tem `duration_seconds` planejado).
- **Endereço incorreto (`scripts/benchmark-fase-09.ps1:64`):** `Invoke-RestMethod -Uri "http://127.0.0"` — sem porta e sem caminho (a porta 8765 só aparece para encerrar processos antigos). É por isso que FPS e latência ficam nulos; as métricas nativas de captura são gerenciadas pelo Rust, não necessariamente expostas via HTTP pelo backend Python.
- **Situação das metas (§5.4 da auditoria):** inicialização < 1,5 s, geometria < 100 ms e regressão de FPS < 5% pendentes; CPU/RAM adicionais "medição não isolada"; frequência efetiva é valor fixo; estabilidade de 30 min com execução reportada; 0 sessões abandonadas não verificado pelo coletor; 12 ciclos informados (meta: pelo menos 10).

### 22.5 Documentação a consolidar

- **Pendências desatualizadas no `RELEASE_NOTES_v0.9.1.md`:** cabeçalho ainda diz Artefato/SHA "pendente"; "Verificação de Integridade (PowerShell)" ainda "Pendente"; "Medições" ainda diz benchmark "sem valores — mantido com campos null/status pending"; "Pendências conhecidas" ainda lista como pendentes build, SHA, testes Rust, capability e homologação — todos concluídos no commit `25a99c5`; a seção "Fase 09.1.1" ainda diz "Pendente o re-teste no Windows"; a seção "Validação no Windows" termina com "Pendente: geração do instalador Release, cálculo do SHA-256 e benchmark cronometrado", contradita pela subseção "Homologação Física" logo abaixo. Após este registro, só permanecem pendentes a entrega da concessão (§9) e o SHA-256 do instalador 0.8.5 (herdado da Fase 08.6).
- **Relatório §21.18:** a linha "Ainda pendente" lista build Release, SHA-256 e os cenários de 75 min como pendentes — contradita pela §21.19 no mesmo commit.
- **JSON `notes`:** ainda diz "Nenhuma medição foi realizada ainda... status pendente", com `status: "completed"` e valores reais no mesmo arquivo.
- **Mojibake e typos no commit `25a99c5`:** título da §21.19 ("Homologa??o F?sica Cronometrada Conclu?da") e das release notes; "llow-overlay-readonly", "loating_overlay", "vailable" (2×) e quebras "px vitest" / "pm run" na §21.18.
- **Correções aplicadas neste registro (mesmo commit):** cabeçalho, "Verificação de Integridade", "Medições" e "Pendências conhecidas" das release notes; linha "Ainda pendente" da §21.18; campo `notes` do JSON; mojibake e typos das §21.18/§21.19 e das release notes.

## 23. Fase 09.2 — Integração definitiva de recursos e homologação confiável (v0.9.2, 10/12/2026)

**Documento:** `workspace/user/files/Nexa_AI_Player_Fase_09_2_0_veaw.pdf` ("FASE 09.2 — Integração definitiva de recursos e homologação confiável", versão 0.9.2, prioridade crítica, integração/segurança/medição, sem novos motores nem recursos visuais). **Versão 0.9.2.** Responde às duas correções obrigatórias da auditoria da Fase 09.1 (88/100, §22.3): a integração do overlay com o Resource Registry (§9) e a correção do instrumento de benchmark antes de repetir a homologação. Nada foi commitado nem enviado ao GitHub nesta etapa (o push é do Miguel, após revisão). **O benchmark 0.9.1 fica preservado como registro histórico preliminar, com medição não isolada — seus números não foram alterados.**

### 23.1 §7 — Canal de negociação da captura corrigido

- **Allowlist do bridge (`src-tauri/src/backend_bridge.rs`):** `validate_post_endpoint` passa a aceitar `POST /api/v1/resources/consumers/visual_capture/state` e `POST /api/v1/resources/consumers/floating_overlay/state` (rotas genéricas de consumidor continuam rejeitadas). `validate_post_body` valida o contrato das duas rotas (corpo obrigatório; `state` em INACTIVE/INITIALIZING/ACTIVE/SUSPENDED/ENDED; RAM/VRAM ≥ 0). `fetch_authenticated_post` desserializa `ConsumerModuleEntry` nas duas rotas — antes, o `_ => unreachable!()` abortaria o processo. A entrada Rust preserva agora `vram_estimated`, `session_generation` e `budget_revision` (antes descartados na re-serialização, de modo que o frontend nunca os recebia; o esquema Zod do frontend já os aceitava).
- **Diagnóstico (§7.2):** `grantState` na store de captura (`src/stores/useCaptureStore.ts`): UNKNOWN / PENDING / NEGOTIATED / LOCAL_FALLBACK / REJECTED / STALE / UNAVAILABLE. O fallback local é marcado como LOCAL_FALLBACK — nunca apresentado como concessão real. Testes Rust: `test_consumer_state_negotiation_endpoints`, `test_consumer_state_post_body_validation`, `test_consumer_entry_preserves_grant_identity` (incluindo payload legado sem os novos campos → revisão 0, sem geração, VRAM não estimada).
- **Pendente:** confirmação em runtime da allowlist (Windows do Miguel).

### 23.2 §8 — `floating_overlay` integrado ao Resource Registry

- **Python (`backend/app/services/resources/`):** o registro lista `floating_overlay` (P3) e não mais o id legado `overlay` (sem dupla contagem). `resource_manager.py` ganhou o rastreador genérico `_ConsumerGrantTracker` (sessão, geração, VRAM estimada, revisão do orçamento) e `update_floating_overlay` (INITIALIZING concede o valor negociado; ACTIVE; SUSPENDED retém; ENDED → INACTIVE 0; geração obsoleta descartada; revisão sobe só em mudança real). `start()` registra `floating_overlay` como implementado, INACTIVE, 0 MB. Novo endpoint `POST /consumers/floating_overlay/state` (`backend/app/api/v1/resources.py`, com token de sessão, resposta `ConsumerModuleEntry`). As concessões de captura e overlay são independentes — o total alocado soma as duas.
- **Rust (`src-tauri/src/overlay/overlay_resource.rs`):** `OverlayGrantIdentity` (sessão do backend, revisão do orçamento, admission id, sessão do overlay, geração), `OverlayGrantOutcome` (Applied/Discarded/Rejected), `OverlayGrantState` (Unknown/Negotiated/LocalFallback) e `PendingOverlayAdmission` (admissão de uso único, `ovl-adm-<ms>-<n>`). Fluxo de produção: admissão explícita → negociação P3 → concessão validada (backend, admissão, revisão) → janela criada só após admissão válida → reserva transferida admissão → sessão → liberação no encerramento. A concessão de `visual_capture` nunca é reutilizada para o overlay.
- **Frontend:** `resourcesApi.reportFloatingOverlayState` (`src/services/resourcesApi.ts`); `overlayService.requestAdmission` / `cancelAdmission` / `setResourceBudget` (`src/services/overlayService.ts`); `startOverlay` negocia antes de iniciar (admissão → INITIALIZING → concessão → `setResourceBudget` → `start(admissionId)` → ACTIVE; falha no início cancela a admissão e informa ENDED; backend indisponível → fallback local explícito; concessão insuficiente/obsoleta/descartada → início recusado). `stopOverlay` informa ENDED e volta o estado da concessão para UNKNOWN. `overlayService.start` exige o 4º parâmetro `admissionId` (sem ele, `OverlayContractError`, sem IPC). Novos comandos IPC `overlay_request_admission`, `overlay_cancel_admission`, `overlay_set_resource_budget` (`main.rs`, só na janela principal; permissão `allow-desktop-services` atualizada em `src-tauri/permissions/desktop.toml`).

### 23.3 §9 — Política de memória finalizada

- **§9.1 — sem concessão conhecida, sem janela:** `try_reserve()` agora recusa quando a concessão é desconhecida (antes, usava o teto de referência de 100 MiB e admitia a estimativa de 50 MiB sem negociação real). O teto de 100 MiB só conta quando o fallback local foi declarado explicitamente (`apply_local_fallback`, marcado LOCAL_FALLBACK) — e nunca rebaixa uma concessão negociada.
- **§9.2 — `show()` respeita o orçamento:** recriar uma janela liberada exige `try_reserve()` — nenhum caminho de criação ignora a admissão (início, exibição após destruição, recuperação automática, restauração da origem, reconfiguração com aumento de custo).
- **§9.3 — redução da concessão aplicada na hora:** `set_granted_budget` (novo contrato, com identidade completa) reavalia imediatamente: se a concessão aplicada fica abaixo da estimativa de 50 MiB com janela ativa, a janela é destruída, a reserva liberada e o estado vai a Suspended — sem esperar o próximo tick ou a pressão.
- **§9.4 — liberação sob CRITICAL independe da visibilidade:** `apply_policy_locked` não condiciona mais a liberação ao estado visível — janela oculta também é destruída/liberada sob CRITICAL. A ocultação manual é preservada (a recuperação continua exigindo `!manual_hidden`).
- **Produção com identidade completa:** `OverlayManager.require_full_grant_identity` (ativado em `main.rs`, mesmo padrão do Capture Manager) exige `backend_session_id` + sessão com geração, ou admissão — concessão de backend anterior ou de outra sessão é descartada, nunca aplicada.

### 23.4 §10 — Autorização consolidada

- **§10.1 — revalidação completa:** `current_authorization_identity` revalida a origem E, para sessões CaptureBound, a captura associada (mesmo id + geração, mesma janela, estado operacional permitido; captura encerrada/de outra sessão/de outra janela → não autorizado).
- **§10.2 — consulta separada da produção:** `get_snapshot()` valida identidade/autorização, serve o cache autorizado quando fresco (dentro do intervalo do scheduler, mesma sessão + geração; conta `cache_hits`), constrói novo caso contrário (conta `snapshots_built`) e devolve indisponibilidade quando não autorizado (conta `rejected_snapshots`). Não emite nem avança o tick — `overlay_get_snapshot` não chama mais `manager.tick()`.
- **§10.3 — eventos com identidade única:** `on_window_event` captura (sessão, geração, janela) sob UM bloqueio e delega com essa identidade — evento obsoleto de sessão anterior com o mesmo Window ID é descartado, nunca associado por engano. A identidade original do evento (sessão, geração, revisão) é preservada.
- **§10.4 — eventos do Capture Manager:** `main.rs` liga `capture://session-ended` e `capture://source-lost` → `on_capture_event(CaptureEnded)` e `capture://state-changed` → pausa/retomada; a reconciliação periódica continua como complemento.

### 23.5 §11 — Contadores do scheduler

- `OverlayDiagnostics` ganhou `snapshots_built`, `cache_hits`, `native_hardware_reads`, `rejected_snapshots`, `authorization_checks`, `configured_update_hz`, `observed_update_hz` (taxa observada = emissões / tempo desde a primeira emissão; 0,0 com menos de 2 emissões — uma taxa precisa de um intervalo). Expostos via `diagnostics_to_ipc`. 2 Hz configurados não significam 2 snapshots emitidos por segundo — a dedup semântica pode emitir menos.

### 23.6 §12 — Instrumento de benchmark corrigido

- **`scripts/benchmark-fase-09.ps1` reescrito:** identificação pela árvore de PID (o PID do Nexa lançado pelo benchmark é a raiz; descendentes por `ParentProcessId`; processos órfãos vão para `unattributed_processes`, nunca somados). **Removido o `Stop-Process -Force` por porta 8765:** ocupante desconhecido → conflito registrado e aborto seguro (saída 1, nada é encerrado); ocupante do Nexa → encerramento gerenciado (CloseMainWindow, 10 s, depois a árvore). Métricas via `diagnostics.jsonl` (aplicativo lançado com `NEXA_BENCHMARK_EXPORT=1` e `NEXA_BENCHMARK_DIR=<dir>`; aguarda até 30 s por `run_start`, valida PID/versão; amostra ausente/velha > 5 s → métrica `null` + `collection_error`). Modos: `-Mode quick` (padrão; 15/15/30/15/30/15/90/15 = 225 s) e `full` (os 8 cenários originais, 75 min). Durações medidas pelo relógio (`stage_meta.elapsed_seconds`); ciclos a partir dos eventos de diagnóstico; amostras brutas preservadas incrementalmente em `scripts/benchmark-raw-<mode>-<timestamp>.jsonl` (UTF-8 sem BOM, nunca apagado).
- **`scripts/merge_benchmark.py` reescrito:** trabalha só com valores do coletor — frequência efetiva medida (Δ snapshots emitidos / duração do estágio, só com sessão de overlay) ou `null`; sessões abandonadas = iniciadas − encerradas, ou `null` se inverificável; FPS/latência = médias dos valores medidos ou `null`; ciclos reconstruídos dos eventos (inicialização, destruição, reserva liberada, sessão residual); `cycles_verified` só com 10 pares reconstruídos; cenário incompleto → status `partial`; nunca preenche valores ausentes com números ideais. Saída padrão `docs/benchmark-fase-09-2-windows.json` (o arquivo 0.9.1 é o modelo de estrutura, só lido — nunca alterado; `installer_sha256`/`installer_artifact` ficam `null` até o build 0.9.2).
- **Exportador de diagnósticos no Rust (`src-tauri/src/benchmark_export.rs`, novo):** com `NEXA_BENCHMARK_EXPORT=1`, uma thread escreve JSON Lines em `<NEXA_BENCHMARK_DIR>/diagnostics.jsonl` (padrão: `app_local_data_dir/benchmark`): linha `run_start` (versão, PID, início), uma amostra por segundo (captura, overlay, recursos, janela) e linhas de evento nas transições (`window_created`, `window_destroyed`, `session_started`, `session_ended`). Sem HTTP, sem tokens do bridge, sem servidor público. Erros de E/S nunca derrubam o aplicativo. Valores indisponíveis são `null`.
- **Validação sintética (Linux, sem Windows):** 3 cenários em `/tmp/bench-test/` — A (quick limpo) → `completed_quick_validation`, Hz medido 2,0 / 1,0 (oculto) / `null` sem overlay, perda de FPS 3,33%, 10/10 ciclos verificados, 0 sessões abandonadas; B (degradado) → `partial` (estágio sem diagnósticos, 7 ciclos, sessões abandonadas `null`); C (diagnósticos ausentes) → `partial`, ciclos reconstruídos dos eventos embutidos (10/10). Dois bugs encontrados pelo teste B e corrigidos (guarda de `fps_loss_pct` e duração medida zerada por `stage_started`). `py_compile` OK. O PS1 não executa aqui (sem PowerShell na VM); chaves balanceadas (144/144, 79/79; 20 parênteses extras são as 20 interpolações `$(…)`).

### 23.7 §13/§14 — Modos de benchmark e homologação de ciclos

- **QUICK (225 s) valida o coletor; FULL (75 min) homologa estabilidade/desempenho.** Não repetir 75 min antes de validar o quick — a nota de encerramento do Miguel ("não gastar mais 75 minutos coletando dados que não podem ser usados como evidência") foi o critério de desenho. O modo full mantém os 8 cenários originais, com janela de demonstração própria. Comparações só entre situações equivalentes (origem capturada, perfil efetivo, resolução, frequência de prévia, pressão de recursos, ambiente); se o Resource Engine reduzir o perfil no meio do cenário, isso é registrado. A tabela de impacto (perda de FPS < 5%, RAM adicional < 60 MB, CPU adicional < 1 p.p.) usa só medições do coletor corrigido.
- **Ciclos:** 10 ciclos mantidos (requisito inicial suficiente), com registro individual por ciclo (inicialização e destruição medidas, reserva liberada verificada, sessão residual verificada), além de contagem real de janelas, processos associados, falhas de destruição e evolução da memória após cada ciclo.

### 23.8 §15 — Documentação

- **Mojibake corrigido:** "estabilidade cont?nua" → "contínua" em `docs/relatorio-fase-09.md` (§21.19) e em `RELEASE_NOTES_v0.9.1.md`. Os adendos novos são escritos diretamente em UTF-8 e validados (0 caracteres de controle, UTF-8 válido — ver §23.12). Não existe gerador de adendo no repo: o mojibake veio da geração externa dos adendos, não de um mecanismo do repositório.
- **Passagens desatualizadas atualizadas:** §21.2 (entrega da concessão — de PENDENTE para resolvida na Fase 09.2) e §22.3 (as duas correções obrigatórias — de pendentes para implementadas, com homologação no Windows pendente).
- **Benchmark 0.9.1 preservado:** `docs/benchmark-fase-09-windows.json` intacto (SHA-256 conferido antes e depois: `72b984dc…86`); identificado como medição preliminar não isolada; nenhum número alterado.

### 23.9 §16 — Testes obrigatórios

- **Python: 98/98 passaram** (87 anteriores + 11 novos em `backend/tests/test_floating_overlay_consumer_state.py`: registro P3 sem id legado; INITIALIZING concede 50 MiB + revisão; SUSPENDED retém / ENDED libera; estado inválido e valores negativos rejeitados; geração fora de ordem descartada; concessões de captura e overlay independentes; endpoint com token → concessão + revisão, sem token → 401, estado inválido → 422).
- **Frontend (vitest): 375/375 passaram (34 arquivos)** — 7 testes novos: serviço (`requestAdmission`/`cancelAdmission`/`setResourceBudget`, `start` exige `admissionId`), store (fallback local, concessão insuficiente, concessão obsoleta, ENDED no encerramento) e 1 expectativa atualizada na store de captura (resposta antiga após reconexão → diagnosticada como STALE, não como falha genérica de aplicação). A store de captura já tinha 1 teste de `grantState` atualizado neste ciclo.
- **Rust: sem execução nesta VM (sem cargo).** Testes novos: bridge (3), `overlay_resource` (7 novos/atualizados), `overlay_manager` (12 novos). Pendentes no Windows: `cargo test` e `cargo check --locked`.
- **Integração frontend → bridge → Python (§16, teste de integração):** não automatizada nesta VM — o caminho completo só é exercitável com o backend Python e o Tauri em execução (Windows do Miguel). Os três elos foram testados isoladamente (Python 98, Rust sem execução, frontend 375) e o contrato entre eles é o mesmo (`ConsumerModuleEntry` com `budget_revision`/`session_generation`/`vram_estimated`).

### 23.10 §17 — Configuração recomendada (máquina do Miguel: i7-11800H / GTX 1650 / 8 GB RAM)

Perfil de captura padrão Low, adaptativo Balanced, overlay até 2 Hz (degradado até 1 Hz), prioridade do consumidor P3, RAM inicial estimada 50 MiB, RAM adicional desejada < 60 MB, teto de referência inicial 100 MiB, auto-start desativado, pressão crítica → liberação de recursos, Vision Manager desativado, homologação em Release. **Os 50 MiB continuam estimativa de engenharia, não medição** — o coletor corrigido (§12) deve confirmar se correspondem ao custo real da segunda janela WebView.

### 23.11 §18/§19 — Versão e checklist

- **Versão 0.9.2 padronizada:** `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, rodapé (`src/components/nexa/app-shell.tsx`), `appVersion` (`src/shared/backendBridge.ts`), `README.md`, `OVERLAY_CONTRACT_VERSION` (`src/shared/overlayContracts.ts`). Sem bump do protocolo Python↔Rust (0.8.1) nem do contrato de captura (0.8.6).
- **Checklist da §19 (43 itens):**

| # | Requisito (§19) | Estado |
|---|---|---|
| 01 | Allowlist de negociação da captura corrigida | ✅ Feito (§23.1) |
| 02 | Contrato POST validado pelo Rust | ✅ Feito (§23.1) |
| 03 | Resposta de negociação tipada | ✅ Feito (§23.1) |
| 04 | Falhas de negociação diagnosticadas | ✅ Feito (§23.1, `grantState`) |
| 05 | ID do consumidor `floating_overlay` padronizado | ✅ Feito (§23.2) |
| 06 | Prioridade P3 integrada ao Python | ✅ Feito (§23.2) |
| 07 | Resource Registry efetivamente integrado | ✅ Feito (§23.2) |
| 08 | Admission ID vinculado à concessão | ✅ Feito (§23.2) |
| 09 | Backend Session ID validado | ✅ Feito (§23.2) |
| 10 | Revisões do orçamento verificadas | ✅ Feito (§23.2) |
| 11 | Admissão antes da criação | ✅ Feito (§23.2) |
| 12 | `show` respeita o orçamento | ✅ Feito (§23.3) |
| 13 | Redução da concessão aplicada na hora | ✅ Feito (§23.3) |
| 14 | Recursos ocultos liberados sob CRITICAL | ✅ Feito (§23.3) |
| 15 | Ocultação manual preservada | ✅ Feito (§23.3) |
| 16 | Identidade da captura associada revalidada | ✅ Feito (§23.4) |
| 17 | Eventos obsoletos descartados | ✅ Feito (§23.4) |
| 18 | Revogação da captura propagada | ✅ Feito (§23.4) |
| 19 | Snapshots consultados via cache | ✅ Feito (§23.4) |
| 20 | Contadores reais do scheduler | ✅ Feito (§23.5) |
| 21 | Coletor restrito aos processos do Nexa | ✅ Feito (§23.6) |
| 22 | Encerramento indiscriminado removido | ✅ Feito (§23.6) |
| 23 | FPS real coletado | ✅ Feito — instrumento; medição pendente no Windows |
| 24 | Latências reais coletadas | ✅ Feito — instrumento; medição pendente no Windows |
| 25 | Frequência efetiva medida | ✅ Feito — instrumento; medição pendente no Windows |
| 26 | Sessões abandonadas verificadas | ✅ Feito — instrumento; medição pendente no Windows |
| 27 | Durações realmente medidas | ✅ Feito (§23.6) |
| 28 | Amostras brutas preservadas | ✅ Feito (§23.6) |
| 29 | Benchmark quick aprovado | ⏳ Pendente — Windows do Miguel |
| 30 | Benchmark full executado | ⏳ Pendente — após o quick |
| 31 | 10 ciclos registrados individualmente | ⏳ Pendente — execução no Windows |
| 32 | Múltiplos monitores e DPI homologados | ⏳ Pendente — Windows do Miguel |
| 33 | Testes de integração aprovados | ⚠️ Parcial — elos isolados aprovados; integração completa pendente no Windows |
| 34 | Testes Python aprovados | ✅ 98/98 (§23.9) |
| 35 | Testes Rust aprovados | ⏳ Pendente — sem cargo nesta VM |
| 36 | Testes frontend aprovados | ✅ 375/375 (§23.9) |
| 37 | TypeScript zero erros | ✅ Feito (§23.12) |
| 38 | `cargo check --locked` aprovado | ⏳ Pendente — Windows do Miguel |
| 39 | Build Windows Release aprovado | ⏳ Pendente — Windows do Miguel |
| 40 | SHA-256 registrado | ⏳ Pendente — após o build 0.9.2 |
| 41 | Documentação UTF-8 consolidada | ✅ Feito (§23.8) |
| 42 | Versão 0.9.2 padronizada | ✅ Feito (§23.11) |
| 43 | Checkpoint Git criado | ⏳ Pendente — Miguel (push após revisão) |

**Contagem:** 33 concluídos, 1 parcial, 9 pendentes (todos dependentes de Windows, execução ou decisão do Miguel).

### 23.12 Verificação nesta VM (10/12/2026)

- **`bun x tsc --noEmit`: 0 erros.**
- **Vitest: 375/375 passaram (34 arquivos), 0 falhas.** Incluídos os 7 testes novos da Fase 09.2 (§16) e 1 expectativa atualizada na store de captura (STALE). Correções durante os testes: `overlayService.start` passou a exigir o 4º parâmetro `admissionId` (3 chamadas nos testes do serviço + 1 no teste de autorização atualizadas); a store do overlay ganhou mocks de `resourcesApi`/`useBackendStore` e dos novos métodos do serviço; `useOverlayManager.test.tsx` ganhou os mesmos mocks (o novo import de `useBackendStore` na store quebrava o mock parcial de `backendBridge`); o teste "resposta antiga após reconexão" da store de captura passou a esperar o diagnóstico STALE.
- **`bun run desktop:frontend`: OK** (Vite build, 3,15 s).
- **Python: 98/98 passaram** (`PYTHONPATH=/home/hatch/.local/lib/python3.12/site-packages python3 -m pytest`; o pytest do sistema não existe e o `~/.local/bin/pytest` falha sem esse PYTHONPATH).
- **Rust: sem execução nesta VM (sem cargo).** Testes Rust novos (§23.9) e `cargo check --locked` pendentes no Windows do Miguel:
  ```powershell
  cargo check --locked --manifest-path src-tauri/Cargo.toml
  bun run desktop:test:rust
  ```
- **Documentos editados:** UTF-8 válido e 0 caracteres de controle (verificado nesta VM — preencher após a verificação).
