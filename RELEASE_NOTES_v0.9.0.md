# Nexa AI Player — Release Notes v0.9.0

**Data:** 2026-12-09
**Plataforma:** Windows x64 (NSIS Setup)
**Artefato:** `Nexa AI Player_0.9.0_x64-setup.exe` — **pendente** (build na integração; tamanho e hash a preencher após o build)
**SHA-256:** **pendente** (hash a preencher após o build)

> **Nota:** esta etapa é a entrega da **Fase 09 — Overlay e interface flutuante** (PDF da fase, v0.9.0). A implementação do frontend (interface + documentação) e o core do overlay (store, serviço IPC, contratos e backend Rust) foram escritos em paralelo por agentes diferentes no mesmo clone; os testes de frontend, o TypeScript e o build do frontend desktop foram executados e aprovados nesta VM (seção "Testes"). O build Tauri Windows/NSIS, os testes Rust e a homologação física (consumo real do novo WebView, impacto sobre o FPS, ciclos de criação/destruição, estabilidade) ainda não foram executados — dependem do Windows do Miguel. Nada aqui foi inventado: sem build e sem medições, não há tamanho, hash ou números de desempenho.

---

## O que mudou (Fase 09 — Overlay e interface flutuante)

A v0.8.6 fechou a Fase 08 com a captura homologada (95/100, 23/23 itens da auditoria concluídos, benchmark integrado registrado). A Fase 09 adiciona a interface flutuante inteligente: uma segunda janela WebView que apresenta os indicadores da captura e dos recursos, sem reconstruir os motores existentes e sem acessar pixels.

### 1. Overlay Manager e janela flutuante — código, integração

- **Segunda janela nativa (Tauri 2):** janela `overlay`, transparente, sem decorações, fora da barra de tarefas, sempre no topo condicionado ao modo ativo, sem capturar foco no modo informativo, visibilidade inicial oculta, inicialização sob demanda, uma única janela. A janela principal continua responsável pelas configurações, autorizações e controles administrativos; a flutuante, exclusivamente pela apresentação.
- **Máquina de estados independente:** `UNAVAILABLE`, `IDLE`, `VALIDATING`, `INITIALIZING`, `VISIBLE`, `INTERACTIVE`, `HIDDEN`, `SUSPENDED`, `REPOSITIONING`, `STOPPING`, `STOPPED`, `ERROR`. O estado do Capture Manager não é usado como substituto do estado do overlay.
- **Sessões e gerações:** cada sessão de overlay possui identificação própria associada à origem autorizada (Session ID, geração, Window ID, geração da seleção, Capture Session ID e geração, revisões de geometria e configuração). Revogação propaga ocultação e invalidação imediatas; eventos atrasados de sessões encerradas são descartados; uma alteração de seleção nunca transfere silenciosamente a interface para outra origem.
- **Três modos:** Informativo (padrão, somente leitura, sem capturar foco), Interativo (ativado explicitamente; reorganizar painéis, ajustar configurações, reposicionar dentro dos limites) e Compacto (só estado da sessão, perfil efetivo, FPS processados e alertas essenciais).
- **Overlay Data Aggregator:** snapshots tipados e ordenados (Session ID, geração, sequência, timestamp, status da origem, estado da captura, pressão, métricas de hardware e de captura, idade dos dados, telemetria, alertas). Somente metadados e indicadores autorizados — **nenhum acesso a pixels**, sem `latest_frame_for_consumer`, Frame Buffer ou Vision Manager.
- **Posicionamento e DPI:** reutiliza as informações do Window Manager; âncora 3×3 + posição personalizada, margem em pixels lógicos (padrão 12), coordenadas negativas válidas, limites da área útil respeitados, geometria com revisão monotônica, conversões DPI no Rust.
- **Scheduler adaptativo:** frequências máximas de atualização dos indicadores por perfil — Minimal 1 Hz, Low 2 Hz, Balanced 4 Hz, High 5 Hz, Extreme até 10 Hz. Atualizações suspensas enquanto o overlay está oculto; snapshots repetidos coalescidos, preservando o mais recente.
- **Política adaptativa de recursos:** consumidor independente `floating_overlay`, prioridade P3, reserva liberada no encerramento. Por pressão: NORMAL (configuração autorizada), CONSTRAINED (reduzir frequência e efeitos), DEGRADED (interface compacta), CRITICAL (ocultar e liberar a janela quando necessário), RECOVERING (recuperação gradual), PAUSED (suspender atualizações), INITIALIZING (política conservadora), ERROR (ocultar ou encerrar com diagnóstico); telemetria indisponível usa limites conservadores, sem presumir normalidade. Ocultação manual nunca é restaurada automaticamente.

### 2. Comandos IPC e eventos — código, integração

Doze comandos tipados (`overlay_get_capabilities`, `overlay_start`, `overlay_stop`, `overlay_show`, `overlay_hide`, `overlay_set_mode`, `overlay_get_status`, `overlay_get_config`, `overlay_update_config`, `overlay_set_position`, `overlay_get_snapshot`, `overlay_get_diagnostics`), mais `overlay_get_authorization_identity` — este último é uma suposição do agente do core (não listado no PDF §19) a confirmar no Rust. Contratos Zod no frontend (`OVERLAY_CONTRACT_VERSION = "0.9.0"`, próprio do overlay). Eventos `overlay://state-changed`, `overlay://snapshot-updated`, `overlay://geometry-changed`, `overlay://configuration-changed`, `overlay://authorization-revoked`, `overlay://resource-constrained`, `overlay://session-ended`, `overlay://error`, direcionados aos webviews que precisam recebê-los. Capability própria da janela overlay (só `core:event:allow-listen` e `core:event:allow-unlisten`): a janela flutuante não herda as permissões da janela principal.

### 3. Interface — Overlay Management e janela flutuante

- **Página Overlay Management (`/overlay`, menu principal):** Status, Source, Layout Preview, Controls (iniciar, ocultar, encerrar, alternar modo — com autorização explícita), Appearance (tema, opacidade, escala, posição, painéis), Position (âncora, margem, monitor, geometria, DPI), Panels (seleção de indicadores), Performance (frequência e orçamento) e Diagnostics (erros e disponibilidade). Permite configurar a janela flutuante, acompanhar seu estado e visualizar o layout antes da ativação.
- **Janela flutuante (`/floating-overlay`):** monta somente o container leve do overlay (cabeçalho "NEXA" + painéis de captura, hardware, desempenho, recursos, sessão e diagnóstico), sem app shell e sem a estrutura da aplicação principal. Métrica indisponível é exibida como **N/D** — nunca 0%.
- **No navegador,** ambas as páginas informam que o overlay nativo está indisponível — nenhuma sessão operacional é simulada.
- **Vision Manager permanece desabilitado** e o overlay não consome quadros. Nenhuma automação de aplicativos externos.

### 4. Verificação da seção 4 (pendências da Fase 08) — documentação

Verificada antes da escrita dos documentos, sobre a base `b6ca5bc` (detalhes em `docs/relatorio-fase-09.md`, seção 1): política conservadora após desconexão confirmada no código (`invalidate_telemetry_after_backend_loss`, 10 FPS / 416×416 / até 2 buffers, `last_confirmed_pressure` preservado, teste atualizado para 10 FPS); 0 caracteres de controle nos 3 documentos antigos, UTF-8 válido; Vision Manager desabilitado por padrão confirmado (`enabled: AtomicBool::new(false)`); limitações do benchmark integrado confirmadas — o JSON registra **somente CPU e RAM por estágio** (sem FPS, latência ou durações) e, portanto, não comprova 30 FPS de Balanced no aplicativo. A contradição interna de `docs/relatorio-fase-08.md` sobre o benchmark integrado ("pendente" no resumo e na seção 20.2.2 vs. "concluído" na homologação da v0.8.6) foi corrigida na integração com um adendo ao final do relatório.

### 5. Versionamento — código, integração

**Não mudou:** o protocolo Python↔Rust continua `0.8.1` — nenhum envelope mudou. **`CAPTURE_CONTRACT_VERSION` continua `0.8.6`** (frontend e Rust) — o overlay apenas consome snapshots, sem alterar contratos de captura. O contrato próprio do overlay é `0.9.0`. A versão comercial 0.9.0 foi padronizada no código na **integração** (`src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, `src-tauri/Cargo.lock`, rodapé, `appVersion`, `README.md`).

### 6. Rota da janela flutuante — corrigida no `c863ce7` (Miguel)

A janela flutuante é criada em `src-tauri/src/overlay/overlay_window.rs:89` com `WebviewUrl::App("/floating-overlay")`. A auditoria da Fase 09 (09/12/2026, seção 5.3) conferiu o arquivo e confirmou a correção — não precisa realizar novamente.

## Testes

Resultados reais medidos nesta VM (Linux, Bun):

* **Frontend — vitest (suíte completa): 361/361 passando, 33 arquivos, 0 falhas.** Overlay: store 32/32, contratos 16/16, componentes 16/16, serviço IPC 14/14, rotas 2/2 — **80/80**.
* **`tsc --noEmit`: 0 erros.**
* **`bunx eslint` (arquivos tocados): limpo.**
* **`bun run desktop:frontend`: OK** (2,96 s; rotas `/overlay` e `/floating-overlay` presentes no bundle).
* **Não executados aqui:** `cargo test`, `cargo check --locked`, testes de integração nativos e `pytest` (backend Python inalterado nesta fase; referência v0.8.6: 87/87) — pendentes no Windows do Miguel, sem `cargo` nesta VM.

---

## Verificação de Integridade (PowerShell)

**Pendente** — sem artefato nesta etapa (build Tauri Windows não executado aqui; a integração fará o build). Após o build, preencher:

```powershell
Get-Item "Nexa AI Player_0.9.0_x64-setup.exe" | Select-Object Name, Length
Get-FileHash "Nexa AI Player_0.9.0_x64-setup.exe" -Algorithm SHA256
```

Após o build, registrar o tamanho e o hash aqui e no relatório — nenhum valor inventado.

## Medições

Ver `docs/relatorio-fase-09.md` (seções 10 e 14) e `docs/benchmark-fase-09-windows.json` (estrutura do procedimento, sem valores). **O consumo real do novo WebView ainda não foi medido.** Valores de referência da Fase 08 (benchmark integrado, release): RAM total 677,49 MB em Low com prévia — WebView2 476,18 MB (~70,5%), Rust/Tauri 81,55 MB, Python 110,32 MB, conhost 7,05 MB. Metas da Fase 09 a comprovar no Windows: inicialização do overlay abaixo de 1,5 s; CPU adicional em Low abaixo de 1 p.p.; RAM adicional desejada abaixo de 60 MB (máxima inicial de referência 100 MB); regressão do FPS de captura inferior a 5%; estabilidade 30 min; 10 ciclos de criação e destruição; 0 sessões abandonadas. **Não repetir o benchmark nativo de 75 minutos da Fase 08** se os componentes nativos da captura permanecerem inalterados.

## Pendências conhecidas (não bloqueiam o uso)

* **Build Tauri Windows/NSIS da v0.9.0** — feito em 09/12/2026 pelo Miguel: instalador `Nexa AI Player_0.9.0_x64-setup.exe`, 3,91 MiB. **SHA-256 do instalador** — ainda pendente; nenhum número inventado.
* **Testes Rust (`cargo test`, `cargo check --locked`)** — executados em 09/12/2026 pelo Miguel: 370 passaram, 1 falhou (teste DEGRADED desatualizado, corrigido neste commit), 1 ignorado; `cargo check --locked` OK. Reexecução do `cargo test` pendente para confirmar 371/372. Testes de integração seguem pendentes.
* **Homologação física da Fase 09** — cenários da seção 27 do PDF (Low e Balanced com/sem overlay, overlay oculto, estabilidade de 30 min, após encerramento, 10 ciclos), consumo real do WebView, impacto sobre FPS, múltiplos monitores e DPI — só no Windows do Miguel.
* **Comando `overlay_get_authorization_identity`** — nome a confirmar no Rust (suposição do agente do core, não listado no PDF §19).
* **SHA-256 do instalador 0.8.5 a recalcular** sobre o instalador real (herdado da Fase 08.6).
* **Frases contraditórias sobre o benchmark integrado** nos documentos da Fase 08 (resumo e seção 20.2.2 dizem "pendente"; homologação da v0.8.6 registra os resultados) — correção na integração.
* O checklist completo da Fase 09 (60 itens, seção 30 do PDF) está em `docs/relatorio-fase-09.md`, seção 15: 40 concluídos, 2 concluídos com ressalva, 18 pendentes (todos dependentes de Windows, integração ou coordenação).

## Correção pós-revisão — 09/12/2026 (commit c863ce7 + correção, sem bump de versão)

O Miguel revisou a v0.9.0 e subiu o commit `c863ce7` ("overlay, mas ainda não mostra informações reais"): leitura real de hardware no Windows, adaptador de contrato IPC, painel de telemetria ao vivo e correções de API Tauri 2. A revisão encontrou a causa: o snapshot era rejeitado na validação do frontend porque `capture_state` e `resource_pressure` iam no formato Debug do Rust ("Capturing"/"Normal") em vez de SCREAMING_SNAKE_CASE ("CAPTURING"/"NORMAL") — a store descartava o snapshot em silêncio e os painéis ficavam sem dados reais. Correção aplicada: nomes no formato do contrato na origem (`overlay_data.rs`, com teste de regressão), eventos `snapshot-updated` roteados também para a janela principal, polling de 1 s removido, `tsc` restaurado (schema sem duplicatas, import de `CaptureProfile`, tons do `Status`). Verificado nesta VM: vitest 361/361, `tsc` 0 erros, eslint limpo, build do frontend OK. `cargo test`, `cargo check --locked`, build Tauri e homologação física seguem pendentes no Windows do Miguel.

## Correção do teste DEGRADED — 09/12/2026

O `cargo test` no Windows do Miguel falhou em 1 teste: `degraded_pressure_forces_compact_effective_mode` esperava que DEGRADED forçasse o modo Compacto, mas o commit `c863ce7` dele mudou isso de propósito para manter o modo solicitado e exibir todos os painéis. Correção: teste atualizado para afirmar o comportamento novo (`degraded_pressure_keeps_requested_mode`) e a política de recursos alinhada (`compact: false` sob DEGRADED, teto de 1 Hz mantido) — antes, o manager ainda redimensionava a janela para 320×120 a cada estado de recurso Degraded, o que cortaria os painéis informativos. Desvio da §17.1 registrado no relatório (seção 19.5). Rust não compilado nesta VM; confirmação pelo `cargo test` no Windows do Miguel.

## Auditoria da Fase 09 — 09/12/2026 (nota 82/100)

Documento: `Nexa_AI_Player_Auditoria_Fase_09.pdf`. **Nota da fase: 82/100** (Fase 08 permanece 95/100); classificação: **correções obrigatórias** antes da aprovação definitiva. Confirmado: pendências da Fase 08 todas resolvidas (sem retorno à Fase 08); Python 87/87 reproduzido pela auditoria; 14 módulos do overlay + adaptador IPC; rota da flutuante já corrigida para `/floating-overlay` (as menções desatualizadas nestes documentos foram corrigidas neste commit). Em aberto: reexecução do `cargo test` após a correção do teste DEGRADED, SHA-256 do instalador 0.9.0, benchmark da Fase 09 e homologação física §27 (detalhes em `docs/relatorio-fase-09.md`, seção 20). Alerta da auditoria (§6): com a RAM global em ~86–88,5%, a política de recursos deve ser preservada — o desvio DEGRADED (manter o modo) é só de exibição e mantém os limites, mas o bypass da pressão crítica no `show()` para fontes live desvia da §17.1 na proteção em si; decisão de manter ou reverter está com o Miguel.

## Homologação Física — v0.9.0 (Windows)

**Parcial (09/12/2026).** Overlay confirmado com dados reais no `tauri dev`: CPU 23–26%, RAM 6,7–6,9/7,8 GB, VRAM 0,2/4,0 GB, GPU GTX 1650, captura 6,9 FPS, telemetria Disponível, CAPTURING. `cargo test` 370 passaram / 1 falhou / 1 ignorado; `cargo check --locked` OK; instalador NSIS 3,91 MiB (SHA-256 pendente). Cenários formais da §27 (5 min por cenário, estabilidade 30 min, 10 ciclos, CPU/RAM da árvore de processos) ainda não executados. Procedimento e estrutura de registro em `docs/benchmark-fase-09-windows.json`.
