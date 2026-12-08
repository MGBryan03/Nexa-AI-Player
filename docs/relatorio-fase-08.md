# Nexa AI Player — Relatório da Fase 08: Motor de captura visual em tempo real

**Versão:** 0.8.0
**Data:** 2026-12-08
**Base:** commit `3f06d29` (Fase 07.2 homologada no Windows, v0.7.2)
**Plataforma-alvo:** Windows 11 x64 (Windows Graphics Capture / Direct3D 11)
**Ambiente de implementação:** VM Linux sem `cargo` nem toolchain Windows — o código Rust/Windows foi escrito com cuidado, seguindo os padrões dos módulos `windows/` existentes, com provedores simulados para os testes, mas **não foi compilado nem executado aqui**. Ver seção 10 (pendências).

## 0. Resumo

A Fase 08 implementa a infraestrutura nativa de captura visual em tempo real da janela explicitamente autorizada pelo usuário: obter, processar, armazenar temporariamente e disponibilizar quadros — sem reconhecimento por IA, sem overlay e sem controle automatizado de aplicativos externos (esses itens continuam fora do escopo).

**O que foi entregue:**

- Módulo Rust `src-tauri/src/capture/` (13 arquivos, ~4.200 linhas): Capture Manager orquestrador, Capture Engine com provedores (WGC no Windows, mock para testes, sem suporte fora do Windows), validador de origem, sessão com máquina de estados, frame buffer circular, scheduler por perfil, transporte binário de prévia, estatísticas com janelas temporais e tipos/erros contratuais.
- 12 comandos IPC Tauri (`capture_*`) e 6 eventos `capture://*`, com validação Zod no frontend e permissões restritas à interface autorizada.
- Frontend: `useCaptureStore` (fonte única de verdade, sem buffers de imagem no Zustand), `captureService`, contratos Zod `0.8.0`, hooks de ciclo de vida e de sincronização de recursos, `CapturePage` com abas (Janela autorizada / Demonstração / Gravação local) e componentes de prévia, métricas, controles e diagnóstico.
- Integração com o Resource Management Engine: consumidor `visual_capture` (P2, 50 MB, ACTIVE) registrado no `start()` do engine; sincronização do estado operacional no AppShell.
- Correções das ressalvas da Fase 07.2 (itens 4.1–4.4 do PDF) **antes** da integração efetiva da captura — ver seção 0.2.
- Versão padronizada 0.8.0 (Rust, frontend, Python, docs, `Cargo.lock` só na entrada do pacote).
- `docs/windows.md` com o checklist de homologação da Fase 08.

**O que NÃO foi implementado (fora do escopo, item 23):** captura oculta/sem autorização; gravação automática em disco; envio de imagens para servidores externos; contorno de proteções de conteúdo; captura automática de outras janelas; injeção de DLL/leitura de memória externa; envio automatizado de teclado/mouse; automação de partidas em jogos de terceiros. Quadros ficam só em memória temporária e são liberados ao fim da sessão.

## 0.1 Correções das ressalvas da Fase 07.2 (item 4 do PDF)

### 4.1 Concorrência da seleção — crítica (corrigida)

`WindowManager` ganhou o campo `selection_guard: Mutex<()>` (em `with_providers`), documentado como o bloqueio **mais externo** da seleção: quem o detém pode travar tracker e registro; nenhum caminho trava tracker/registro antes de adquiri-lo (sem inversão de ordem de locks). A leitura nativa (lenta) sempre acontece fora dele; só a verificação final e a aplicação ocorrem sob ele.

- `select()`: a revalidação do registro foi movida para **dentro** da proteção, imediatamente antes da confirmação no tracker (a entrada precisa ser a mesma validada; divergência → `IdentityMismatch`, ausência → `NotFound`). Confirmação no tracker + incremento da geração + `update_one` no registro sob a mesma proteção.
- `deselect()`: proteção ao redor da deseleção no tracker + incremento da geração.
- `discover_and_update()`: proteção também na seção crítica (gate → monitores → registro), para que nenhuma descoberta se intercale entre a revalidação e a confirmação do `select`. O caminho de gate obsoleto lê snapshot + revisão sob um mesmo bloqueio do registro.
- `refresh_selected_from_native()`: reestruturado com enum `Outcome { Applied, Lost, Done }` e um closure que o devolve. Leitura nativa sem bloqueios; verificação final (`selection_still_current`), validação de identidade, reclassificação, atualização do inventário e incremento da revisão sob `selection_guard`; eventos apenas coletados sob a proteção e emitidos depois; `mark_selected_lost` (que detém a mesma proteção) chamado fora, após liberação.
- `mark_selected_lost()`: adquire `selection_guard` primeiro, depois o tracker; checagem da identidade e marcação sob a mesma proteção.

### 4.2 Revalidação do registro antes de confirmar a seleção — alta (corrigida)

Coberta pela reestruturação do `select()` acima (item 4.1): a revalidação acontece imediatamente antes da confirmação, sob a mesma proteção de concorrência.

### 4.3 Revisão do snapshot em caminhos de cache — alta (corrigida)

- `cached_list_response()`: snapshot e revisão lidos sob o mesmo bloqueio do registro.
- `bump_revision()` chamado **dentro** do bloqueio do registro no `select()`.

### 4.4 Caracteres corrompidos no relatório técnico — baixa (corrigida)

`docs/relatorio-fase-07.md`: corrigidos os caracteres corrompidos nas seções 0.2, 0.3, 5 e 5.1 (23 linhas continham `?`). Ex.: "Homologa??o" → "Homologação", "Vers?es" → "Versões", "Medi??es" → "Medições", "Verifica??o" → "Verificação", "pend?ncias" → "pendências", "m?quina" → "máquina", "n?o" → "não", "se??o" → "seção", e `?` usado como travessão → `—` ou `é` conforme o contexto. Verificação final: **zero linhas restantes com `?`** no arquivo. O histórico da Fase 07 (versões 0.7.1/0.7.2, homologação Windows) foi preservado — só a codificação foi corrigida.

### 4.5 Medições quantitativas de desempenho no Windows — média (PENDENTE)

CPU, RAM, latência de enumeração e atualização de geometria só podem ser medidas no Windows, pelo Miguel. **Registradas como pendentes — nenhum número foi inventado.** Ver seção 10.

## 1. Arquitetura (item 7)

```
janela autorizada
  → Window Manager (identidade, geometria, disponibilidade)
  → Windows Graphics Capture (Direct3D 11)
  → Capture Engine (Frame Buffer, Frame Scheduler, Capture Validator,
                     Capture Statistics, Resource Controller)
  → Native Capture Manager (Rust, orquestrador)
  → IPC Tauri (controle e diagnóstico) / Frame Transport (binário limitado)
  → Capture Management Interface (prévia visual e métricas reais)
```

O Rust é responsável por toda a infraestrutura nativa. **O Python não realiza segunda captura independente da mesma janela** — o backend só registra o Capture Manager como consumidor de recursos (seção 6).

## 2. Módulo Rust `src-tauri/src/capture/` (item 8)

| Arquivo | Papel |
|---|---|
| `mod.rs` | Declara os 13 módulos e re-exporta `CaptureManager` e tipos principais. |
| `capture_types.rs` | Contratos tipados (`CAPTURE_CONTRACT_VERSION = "0.8.0"`); estados, perfis, metadados de quadro, configuração, estatísticas, capacidades, status, transições, diagnóstico, eventos e prévia. |
| `capture_errors.rs` | `CaptureErrorKind` (12 tipos) e `CaptureResult`. |
| `capture_engine.rs` | Traits `CaptureProvider` / `CaptureSessionHandle`; `UnsupportedCaptureProvider` (fora do Windows); `MockCaptureProvider`/`MockCaptureSession` (janela de teste própria, conteúdo determinístico). |
| `capture_wgc.rs` | Provedor Windows Graphics Capture (ver seção 3). |
| `capture_device.rs` | Sonda/criação do dispositivo Direct3D 11 (`D3D11_CREATE_DEVICE_BGRA_SUPPORT`, feature level 11.0); fora do Windows, indisponível com motivo explícito. |
| `capture_session.rs` | Ciclo de vida da sessão (ID único, geração, transições validadas, histórico limitado a 200). |
| `capture_validator.rs` | `validate_source` / `revalidate_source` contra o Window Manager (seção 4). |
| `frame_buffer.rs` | Buffer circular com capacidade 1..=8, descarte do mais antigo com contagem, contabilização de memória. |
| `frame_scheduler.rs` | Ritmo de processamento/apresentação por perfil e pressão de recursos. |
| `frame_transport.rs` | Slot único de prévia reduzida, servida sob demanda (máx. 10 FPS). |
| `capture_statistics.rs` | Estatísticas com janelas temporais de 5 s. |
| `capture_manager.rs` | Orquestrador central (~1.500 linhas com testes). |

Dependências novas no `Cargo.toml` (features do crate `windows` 0.58): `Win32_Graphics_Direct3D11`, `Win32_Graphics_Dxgi`, `Win32_System_WinRT`, `Foundation`, `Graphics_Capture`, `Graphics_DirectX`, `Graphics_DirectX_Direct3D11` — além das existentes da Fase 07. Adicionar features a um crate já no lock não exige novas entradas no lock (a confirmar no Windows com `cargo check --locked`).

## 3. Capture Engine e provedor WGC (item 9)

- **Provedor principal:** Windows Graphics Capture. A sessão usa `IGraphicsCaptureItemInterop::CreateForWindow(HWND)` — a autorização é do Window Manager + `capture_start` explícito; **o provedor nunca escolhe outra janela**. `Direct3D11CaptureFramePool::CreateFreeThreaded`, `CreateCaptureSession`, `StartCapture`, `TryGetNextFrame`, `ContentSize`, `Surface` → `IDirect3DDxgiInterfaceAccess::GetInterface::<ID3D11Texture2D>`, cópia via textura de staging respeitando o `RowPitch` real, `Recreate` na reconfiguração.
- **Disponibilidade validada antes de iniciar:** `capture_get_capabilities` informa `supported`, `wgc_available`, `d3d11_available` e `reason`. Fora do Windows, o provedor retorna `UnsupportedPlatform` com erro controlado — nunca uma captura silenciosa.
- **Sem contorno de proteções de conteúdo:** nenhum mecanismo para contornar proteções foi implementado.
- **Risco conhecido (pendente de `cargo check` no Windows):** nomes de API WinRT e assinaturas (`D3D11CreateDevice`, `CreateTexture2D`) não puderam ser verificados sem cargo neste ambiente.

## 4. Autorização e validação da origem (item 10)

- **A seleção de uma janela para acompanhamento NÃO inicia captura automaticamente.** O início exige ação explícita do usuário (checkbox de autorização + botão "Iniciar captura" na Central de captura; `capture_start` exige `authorized: true`).
- `validate_source` exige seleção com o mesmo `window_id` e estado TRACKING; janela minimizada/oculta/indisponível → `InvalidSource`; sem seleção ou outra janela → `Unauthorized`.
- Comportamentos implementados no `CaptureManager.tick()` (a cada 50 ms) e no `revalidate_source`:
  - válida e autorizada → captura;
  - minimizada → suspensão (indisponibilidade) com retomada automática após revalidação;
  - encerrada → sessão encerrada (`source-lost` + `session-ended`);
  - identidade alterada → autorização invalidada, sessão encerrada;
  - protegida → indisponibilidade;
  - seleção substituída → sessão anterior encerrada;
  - autorização revogada → interrupção imediata.
- **A captura nunca migra silenciosamente para outra janela.** Quadros de sessões anteriores são descartados (validação por `session_id` + geração).

## 5. Máquina de estados, contrato dos quadros e memória (itens 11–14)

- **Estados (item 11):** IDLE, VALIDATING, INITIALIZING, CAPTURING, PAUSED, SUSPENDED, RECONFIGURING, STOPPING, STOPPED, ERROR. Tabela de transições permitidas em `can_transition` (`Error` alcançável de qualquer estado não terminal; `Stopped` só a partir de `Stopping`). Cada sessão tem ID único (`cap-<millis>-<contador>`), geração, motivo das transições, horário de início e origem autorizada.
- **Contrato dos quadros (item 12):** Frame ID, Session ID, Sequence monotônica, Window ID, 4 timestamps distintos (captura, recebimento, processamento, apresentação), Width, Height, Pixel Format, **Row Pitch real (nunca presumido como largura × 4)**, Buffer Size, Capture Latency, Geometry Revision, Availability. Validação de quadro: BGRA8, dimensões iguais às esperadas, `row_pitch >= width × 4`, `bytes.len() == row_pitch × height`; quadro inválido é descartado e contado.
- **Frame Buffer (item 13):** buffer circular (padrão 3 posições, máx. 8), descarte do mais antigo quando o consumidor não acompanha, contagem de descartes, contabilização de memória, liberação em todos os encerramentos. O consumidor nunca acessa um buffer sendo sobrescrito.
- **Memória (item 14):** contexto de 8 GB de RAM; BGRA8 ≈ 4 bytes/pixel. Referência matemática do PDF (não consumo medido): 1280×720, 3 buffers, 30 FPS → 3,52 MiB/quadro, 10,55 MiB de buffers, 105,5 MiB/s. Sem cópias desnecessárias GPU/CPU/Rust/JS; **sem Base64 como transporte contínuo**.

## 6. Scheduler, recursos, geometria e estatísticas (itens 15–18)

- **Scheduler (item 15):** diferencia produção nativa de processamento/apresentação. Perfis: Minimal 10 FPS até 320×320; Low 15 até 416×416; Balanced 30 até 640×640; High 45 até 640×640; Extreme 60 até 960×960; Custom configurável, limitada pelo orçamento. As resoluções são limites da saída processada (com preservação de proporção — nunca distorce retangular para quadrado), não garantia de captura nativa. O controle de FPS limita processamento/entrega, sem presumir alterar a produção do WGC.
- **Recursos (item 16):** `capture_apply_resource_state` aplica NORMAL / CONSTRAINED (metade do FPS, mín. 10) / DEGRADED / CRITICAL (suspensão) / RECOVERING (retomada gradual, máx. 15 FPS). **Pausa manual ou revogação nunca é anulada automaticamente pelo controlador de recursos.** Consumidor Python registrado: `visual_capture` ("Captura visual", "08", P2, ACTIVE, 50 MB de RAM) no `start()` de `resource_manager.py`; o hook `useCaptureResourceSync` (montado no AppShell, ao lado do `useWindowResourceSync`) sincroniza o `operational_state` do backend.
- **Geometria (item 17):** o `tick()` revalida as dimensões reais dos quadros e reconfigura o frame pool quando as dimensões mudam (não a revisão global do Window Manager, que é global e reconfigurar por ela seria espúrio). Quadros incompatíveis com a geração atual são descartados.
- **Estatísticas (item 18):** Capture FPS, Processing FPS, Preview FPS, Dropped Frames, Invalid Frames, Capture Latency, Processing Latency, Frame Age, Buffer Usage, Allocated Memory, Session Uptime, Reconfigurations — com janelas temporais de 5 s para médias. **Todos os campos de taxa/latência são `Option` — `None` = indisponível, nunca zero como substituto.** O frontend exibe "—" para métricas indisponíveis.

## 7. IPC, eventos e transporte (itens 19–20)

**12 comandos IPC** (em `main.rs`, via `generate_handler!`; `capture_error` mapeia erros tipados): `capture_get_capabilities`, `capture_start(window_id, config, authorized)`, `capture_stop`, `capture_pause`, `capture_resume`, `capture_get_status`, `capture_get_statistics`, `capture_get_config` (retorna `{ requested, effective }`), `capture_update_config`, `capture_get_diagnostics`, `capture_get_preview_frame`, `capture_apply_resource_state(state)`. O `CaptureManager` é criado no setup (`CaptureManager::new(window_manager.clone())`, `set_app_handle`, `start_background_tasks`, `app.manage`) e tem `shutdown()` chamado no `RunEvent::Exit` **antes** do shutdown do Window Manager — nenhuma sessão abandonada no encerramento do app.

**Transporte de prévia:** `capture_get_preview_frame` retorna `Option<PreviewFrame>` com bytes BGRA8 já reduzidos (máx. 320×180, proporção preservada, `row_pitch = width × 4`), sob demanda e limitado a 10 FPS; sem Base64, sem fluxo contínuo, sem quadros por eventos JSON. No frontend, os bytes vão direto para um `<canvas>` via `ImageData` (conversão BGRA→RGBA na prévia reduzida), sem passar por estado React.

**6 eventos** (`capture://state-changed`, `capture://statistics-updated`, `capture://configuration-changed`, `capture://source-lost`, `capture://error`, `capture://session-ended`): mudanças relevantes e métricas agrupadas (estatísticas no máx. 1/s), nunca por pixel.

**Capacidades Tauri:** só existe `src-tauri/capabilities/default.json`; os comandos `capture_*` seguem o mesmo padrão dos comandos `window_*`/`backend_*` (permissões autogeradas no build Windows). Verificação da ACL fica pendente para o build no Windows.

## 8. Frontend (itens 21–22)

- **`src/types/capture.ts`**: tipos espelhando `capture_types.rs` (fonte de verdade).
- **`src/shared/captureContracts.ts` + teste**: schemas Zod, `CAPTURE_CONTRACT_VERSION = "0.8.0"` validado literalmente; inclui o schema do par `{ requested, effective }` de `capture_get_config` e do `PreviewFrame`. Garantia em tempo de compilação de que os tipos inferidos dos schemas são atribuíveis às interfaces.
- **`src/services/captureService.ts` + teste**: wrappers dos 12 comandos com validação Zod; no navegador, `CaptureUnavailableError` explícito (sem fallback HTTP); `subscribeCaptureEvents` com os 6 eventos `capture://*` e `CAPTURE_EVENT_NAMES`.
- **`src/stores/useCaptureStore.ts` + teste**: fonte única de verdade (sessão, configuração solicitada/efetiva, estado, métricas, diagnóstico, erros). **Buffers de imagem fora do Zustand** — só metadados da última prévia entram no estado. Assinatura única `acquireCaptureSubscription` (contagem de assinantes, geração, descarte de eventos com revisão menor, descarte de eventos de outra sessão — nem um `session-ended` tardio limpa a sessão nova — remoção de listeners ao desmontar, sem polling).
- **Hooks**: `useCaptureManager` (assinatura ao montar/liberar ao desmontar) e `useCaptureResourceSync` (AppShell).
- **`src/pages/CapturePage.tsx`**: rota `/capture` religada para ela, com abas **Janela autorizada / Demonstração / Gravação local** — a Arena e a reprodução de gravação local foram preservadas (a página antiga `src/capture/capture-page.tsx` continua existindo como referência; seu `Notice` foi atualizado para não deixar texto obsoleto). A aba nativa tem prévia em canvas, identificação da origem via `useWindowStore`, configuração efetiva, controles (Iniciar só com autorização explícita + janela selecionada; Pausar/Retomar/Encerrar), métricas com "—" quando indisponível, estado operacional e diagnóstico. **No navegador, informa explicitamente que a captura nativa está indisponível.**
- **Componentes** `src/components/capture/`: `CapturePreview`, `CaptureMetrics`, `CaptureControls`, `CaptureDiagnosticsPanel`.
- **`src/pages/WindowsPage.tsx`**: texto "Captura ainda não implementada" atualizado para apontar para a Central de captura. Descrição de navegação de `/capture` atualizada em `src/shared/navigation.ts`.

## 9. Metas de desempenho (item 24 — propostas, não resultados)

Equipamento de referência: Intel Core i7-11800H, NVIDIA GTX 1650, 8 GB de RAM. Inicialização < 2 s após autorização; Low 15 FPS; Balanced 30 FPS se sustentável; Extreme 60 FPS experimentais; latência de processamento < 20 ms; CPU adicional em Low < 5 p.p.; RAM adicional em Low < 50 MB; até 3 buffers por padrão; zero processos permanentes adicionais; zero WebSockets adicionais; estabilidade 30 min; zero sessões abandonadas. **São metas propostas, não resultados alcançados — nenhuma foi medida nesta etapa.**

## 10. Testes — resultados reais desta etapa

### Executados aqui (ambiente Linux)

| Suíte | Resultado |
|---|---|
| vitest (suite completa) | **144/144 passando** (eram 120; +24 novos de captura: contratos, serviço IPC, store) |
| `tsc --noEmit` | **limpo, 0 erros** (3 erros corrigidos durante a fase: `SelectedWindowInfo.window`, indexação de `bytes` sob `noUncheckedIndexedAccess`, `operational_state` via `resourcesStatus`) |
| eslint (arquivos tocados) | **limpo** (22 erros de formatação prettier corrigidos com `--fix`) |
| pytest (backend, venv `/tmp/nexa-venv-072`) | **59/59 passando** (eram 56; +3 novos: registro do `visual_capture` e `engine.start()` registrando-o) |
| ruff (arquivos Python tocados) | **limpo** |
| `bun run desktop:frontend` | **build OK** (2,88 s) |

Os testes obrigatórios do item 25 foram cobertos pelos testes Rust do módulo de captura (mock + WindowManager mock) e pelos testes de frontend/Python: captura sem autorização rejeitada; origem inválida rejeitada; inicialização bem-sucedida → CAPTURING; inicializações simultâneas → uma única sessão; quadro inválido descartado; row pitch com padding tratado; buffer saturado → memória limitada; consumidor lento → descarte controlado; pausa manual → entrega suspensa; retomada autorizada → retomada; minimizada → indisponibilidade; restaurada → revalidação; encerrada → sessão encerrada; identidade substituída → autorização invalidada; redimensionamento → pool reconfigurado; quadro de sessão anterior descartado; pressão crítica → suspensa; falha do dispositivo → erro controlado; falha na inicialização → recursos liberados; encerramento durante captura → nenhuma sessão abandonada; navegação entre páginas → nenhum listener duplicado; captura indisponível no navegador → aviso explícito; encerramento e reinicialização → nova sessão independente. Provedor simulado com janela de teste própria de conteúdo visual conhecido (gradiente B/G por posição, canal R = `(sequence * 37) % 256`, A=255) e dimensões controláveis.

### Não executados aqui — PENDENTES de homologação no Windows

- **`cargo test`** (52 testes Rust novos em `src-tauri/src/capture/` + 3 novos em `window_manager.rs` — incluindo os das correções 4.1–4.3 — escritos, não executados: sem `cargo` nesta VM).
- **`cargo check --locked`** (inclui as novas features do crate `windows` e as APIs WinRT/D3D11 de `capture_wgc.rs` / `capture_device.rs`, cujos nomes e assinaturas não puderam ser verificados sem cargo).
- **Build Tauri Windows** (`.exe` + instalador NSIS) e verificação da ACL dos comandos `capture_*`.
- **Testes de integração no Windows** (janela real, WGC real, minimização/restauração/redimensionamento reais).
- **Medições reais de desempenho** (item 4.5 e metas do item 24): CPU, RAM, latência de enumeração e de atualização de geometria, estabilidade de 30 min com captura ativa. **Nenhum número foi inventado.**

O checklist de homologação está em `docs/windows.md` (seção "Homologação da Fase 08").

## 11. Consumo antes/depois da ativação da captura

Sem medições reais nesta etapa (só Windows). Referências de projeto, não medidas:

- **Antes da ativação:** Window Manager registrado com 10 MB de RAM (P1); sem sessão de captura, sem buffers alocados, sem thread de captura.
- **Depois da ativação (projeto):** +50 MB de orçamento registrado para o `visual_capture` (P2, meta do item 24 para Low); buffers limitados a 3 por padrão (máx. 8), com descarte do mais antigo e liberação total no encerramento; uma única thread de fundo (`nexa-capture-manager`, tick de 50 ms); zero processos permanentes adicionais; zero WebSockets adicionais.
- **Comparar no Windows:** medir RAM/CPU do processo antes de iniciar a captura e durante uma sessão Low/Balanced de 30 min, e registrar os valores aqui — sem substituir estas referências por medições que não foram feitas.

## 12. Versão padronizada (0.8.0)

`src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, `src-tauri/src/backend_bridge.rs` (`EXPECTED_BACKEND_VERSION` / `EXPECTED_PROTOCOL_VERSION` + testes), `src/shared/backendBridge.ts` (`CONTRACT_VERSION`, `expectedVersion`, `appVersion`), `src/shared/windowContracts.ts` (`WINDOW_CONTRACT_VERSION`), `src-tauri/src/windows/window_types.rs` (`WINDOW_CONTRACT_VERSION`), `src-tauri/src/windows/window_manager.rs` (teste), `backend/app/core/config.py` (`app_version`, `protocol_version`), `backend/app/schemas/resources.py` (`contract_version`), `src/telemetry/monitoring-page.tsx` (fallback), `README.md`, `backend/README.md`, testes que afirmam a versão, e `src-tauri/Cargo.lock` (só a entrada do pacote `nexa-ai-player`, linha 2028). O histórico em `docs/relatorio-fase-07.md` e o `RELEASE_NOTES_v0.7.2.md` foram preservados (só a codificação UTF-8 do relatório foi corrigida, item 4.4). Os testes de captura usam "0.7.2" intencionalmente como versão **divergente** a ser rejeitada — não é resíduo de versão antiga.

## 13. Arquivos alterados/criados

Ver o commit de release v0.8.0 (SHA no relatório final da fase). Resumo: módulo Rust `src-tauri/src/capture/` (13 arquivos novos), correções em `src-tauri/src/windows/window_manager.rs`, 12 comandos em `src-tauri/src/main.rs`, frontend de captura (tipos, contratos, serviço, store, hooks, página, 4 componentes), integração Python (`resource_manager.py` + teste novo), versão 0.8.0, `docs/relatorio-fase-08.md`, `RELEASE_NOTES_v0.8.0.md`, `docs/windows.md` e `README.md`.
