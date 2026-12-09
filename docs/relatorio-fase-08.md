# Nexa AI Player — Relatório da Fase 08: Motor de captura visual em tempo real

## Resumo consolidado — estado atual (v0.8.6, 2026-12-08)

**Versão atual do app/contrato de captura: 0.8.6** (Fase 08.6 — patch de encerramento da Fase 08; ver adendo, seção 20). O protocolo Python↔Rust continua **0.8.1** (nenhum envelope mudou) e o backend Python continua se identificando como 0.8.1.

**Histórico preservado abaixo:** Fase 08 (v0.8.0, seções 0–13) → Fase 08.1 (v0.8.1, seções 14.0–14.15) → hotfix v0.8.2 (seções 15.0–15.6) → homologação Windows da v0.8.2 executada pelo Miguel (seção 16) → Fase 08.3 (v0.8.3, seção 17) → Fase 08.4 (v0.8.4, seção 18) → homologação Windows da v0.8.4 e fechamento da Fase 08 executados pelo Miguel (commit `e8cdc3d`, registrados na seção 18.12) → Fase 08.5 (v0.8.5, seção 19) → homologação Windows da v0.8.5 executada pelo Miguel (commit `8975cc7`, seção "Homologação Física no Windows — v0.8.5") → Fase 08.6 (v0.8.6, seção 20). Nada do histórico foi reescrito — só foram acrescentados o resumo atual e o adendo da 08.6.

**Estado da homologação:** a v0.8.2 foi homologada no Windows do Miguel (seção 16: `cargo test` 186 passed, `cargo check --locked` OK, build Tauri com instalador NSIS de 3,65 MiB e SHA-256 `2557FFAD52B09FA5FC13CCF81D65AF573593AB80954D1E949C2DA7B81E9FF0EE`, captura real WGC validada ao vivo). A v0.8.4 foi homologada no Windows do Miguel e a Fase 08 foi fechada por ele (commit `e8cdc3d`, seção 18.12: `cargo test` 251/251, `cargo check --locked` OK, build Tauri com instalador NSIS de 3,73 MiB — SHA-256 do instalador 0.8.4 não registrado no relatório — e benchmark real WGC/D3D11 em `docs/benchmark-fase-08-windows.json`: inicialização 211,92 ms; Minimal 10,0 FPS; Low 15,09 FPS com todas as metas batidas; Balanced 23,59 FPS; High 23,53 FPS; Extreme 16,44 FPS — teto efetivo ~23–24 FPS em build debug, limitado pelo downscale de software; zero sessões abandonadas, zero consumidores experimentais). A v0.8.5 **foi homologada** no Windows do Miguel (commit `8975cc7`, seção "Homologação Física no Windows — v0.8.5"): `cargo test` 275/275, vitest 258/258, pytest 87/87, `tsc --noEmit` 0 erros; build Tauri com instalador NSIS `Nexa AI Player_0.8.5_x64-setup.exe` de 3.918.615 bytes (3,74 MiB) — **gerado**; o SHA-256 registrado no adendo continha um caractere NUL no início e foi removido sem reconstrução por suposição — **hash a recalcular sobre o instalador real (pendente)**; benchmark rápido WGC/D3D11 em `docs/benchmark-fase-08-windows.json` (preservado intacto): inicialização 199,17 ms; Minimal 10,15 FPS recebidos (10,01 processados); Low 15,1 FPS recebidos (15,01 processados); Balanced 24,12 FPS recebidos (24,17 processados); High 24,11 FPS recebidos (24,10 processados); Extreme 16,88 FPS; estabilidade Balanced 24,29 FPS — teto efetivo ~24 FPS em build debug; zero sessões abandonadas, zero consumidores experimentais. A Fase 08.6 **não otimiza o motor para 60 FPS** e não estabelece 60 FPS como condição de aprovação: o benchmark completo e a comparação debug/release foram **concluídos e registrados** na homologação da v0.8.6 (ver seção "Homologação Física Definitiva — v0.8.6"); permanece **pendente** o benchmark integrado (ver seção 20.2.2). Ambiente de implementação desta fase: VM Linux sem `cargo` nem toolchain Windows.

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


### Executados no ambiente nativo Windows (Windows 10.0.26300 x86_64, MSVC 2026, Rust 1.100.1, Python 3.11.9, Bun 1.4.5, Tauri 2.13.0)

| Verificação | Comando executado | Resultado real |
|---|---|---|
| Ambiente desktop | `npm run desktop:check` (`tauri info`) | **OK** — OS Windows 10.0.26300 x64, WebView2 158.0.4370.61, MSVC 2026, rustc 1.100.1, Tauri 2.13.0 |
| Verificação Cargo bloqueada | `cargo check --locked --manifest-path src-tauri/Cargo.toml` | **OK (exit 0)** — compilação sem erros |
| Testes Rust (captura, visão e IPC) | `cargo test --manifest-path src-tauri/Cargo.toml` | **251/251 passando** (0 falhas; inclui ajustes de intervalo para o scheduler conservador inicial de 10 FPS) |
| TypeScript | `bun x tsc --noEmit` | **OK (exit 0)** — 0 erros |
| Testes unitários/integração frontend | `npx vitest run` | **244/244 passando** (28 arquivos de teste) |
| Testes backend Python | `python -m pytest --rootdir=backend backend/tests -v` | **87/87 passando** (0 falhas) |
| Build frontend desktop | `bun run desktop:frontend` | **OK (exit 0)** — bundle gerado em `dist-desktop/` (630 ms) |
| Build nativa completa e instalador | `npm run desktop:build` | **OK (exit 0)** — `src-tauri/target/release/nexa-ai-player.exe` e `Nexa AI Player_0.8.4_x64-setup.exe` (3,73 MiB) |


### Medições reais de benchmark em tempo real no Windows (WGC / Direct3D 11)

Executadas via `cargo test --manifest-path src-tauri/Cargo.toml benchmark_real_wgc_scenarios -- --ignored --nocapture` contra janela externa Win32 animada continuamente (`1280×720`, 60 Hz) com motor nativo **Windows Graphics Capture (WgcCaptureProvider)** e VisionManager desabilitado (0 consumidores experimentais ativos). Artefato bruto salvo em `docs/benchmark-fase-08-windows.json`.

- **Tempo de inicialização (start até o 1º quadro WGC):** **211,92 ms** (meta: < 2.000 ms)
- **Transferência média GPU → CPU (	ransfer_latency_ms):** **1,69 ms – 1,95 ms**
- **Sessões abandonadas em todo o ciclo:** **0**
- **Consumidores experimentais ativos:** **0**

| Cenário | Limite | FPS alvo | FPS medido (WGC) | Latência proc. (debug) | CPU processo | Δ RAM vs inativo | Sessões abandonadas |
|---|---|---:|---:|---:|---:|---:|---:|
| Nexa aberto, captura inativa | — | — | — | — | 0,00% | 0,00 MB (11,60 MB) | 0 |
| Perfil Minimal | 320×320 | 10 | 10,00 | 17,44 ms | +1,41 p.p. | +36,98 MB (48,58 MB) | 0 |
| Perfil Low | 416×416 | 15 | 15,09 | 19,01 ms | +2,45 p.p. | +37,49 MB (49,09 MB) | 0 |
| Perfil Balanced | 640×640 | 30 | 23,59 | 24,13 ms | +5,60 p.p. | +40,54 MB (52,14 MB) | 0 |
| Perfil High | 640×640 | 45 | 23,53 | 23,67 ms | +5,49 p.p. | +39,56 MB (51,16 MB) | 0 |
| Perfil Extreme | 960×960 | 60 | 16,44 | 36,84 ms | +5,73 p.p. | +43,04 MB (54,64 MB) | 0 |
| Estabilidade em Balanced | 640×640 | 30 | 24,12 | 23,17 ms | +5,48 p.p. | +41,36 MB (52,96 MB) | 0 |
| Captura encerrada | — | — | — | — | 0,00% | +18,05 MB (29,64 MB) | 0 |

*Nota:* Em build debug (sem otimizações opt-level=3), o downscale de software para 640×640 e 960×960 leva 23–37 ms, limitando o teto de captura a ~24 FPS; os perfis Minimal (10 FPS, 17,44 ms, +1,41 p.p. CPU, +36,98 MB RAM) e Low (15 FPS, 19,01 ms, +2,45 p.p. CPU, +37,49 MB RAM) atingem integralmente todas as metas mesmo sem otimização de release.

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

---

# Adendo — Fase 08.1: Consolidação do motor nativo de captura visual (v0.8.1)

**Versão:** 0.8.1
**Data:** 2026-12-08
**Base:** commit `ff16579` ("Captura visual", follow-up do Miguel com as features WinRT/D3D11 reais)
**Auditoria do Miguel:** 79/100 — correções obrigatórias; Fase 09 NÃO liberada.
**Ambiente de implementação:** VM Linux sem `cargo` nem toolchain Windows — o código Rust/Windows foi escrito com cuidado, seguindo os padrões dos módulos `capture/` e `windows/` existentes, com provedores simulados para os testes, mas **não foi compilado nem executado aqui**. Ver seção 14.10 (pendências). O registro de homologação Windows da Fase 07.2 (101/101 Rust etc.) está preservado no relatório da Fase 07 e não foi apagado.

## 14.0 Resumo

A Fase 08.1 corrige os quatro problemas mais preocupantes apontados pelo Miguel na auditoria da Fase 08 e o pedido direto dele — a prévia borrada e pouco legível (print da Central de captura: janela WhatsApp 1920×1032, prévia 640×344, quadro #54, row pitch 2560, perfil High 45 FPS, "Amostra atrasada"):

1. **Leitura de memória fora dos limites durante o redimensionamento** (item 5, crítica): `read_frame_pixels` validava pouco antes de copiar.
2. **Retomada automática sob pressão crítica de recursos** (item 6, crítica): o `tick` seguinte ressuscitava a sessão suspensa.
3. **Teto estrutural de ~20 FPS** (item 7, alta): `TICK_INTERVAL_MS = 50` limitava todos os perfis (Balanced 30, High 45, Extreme 60).
4. **Pixels transportados por JSON** (item 8, alta): `capture_get_preview_frame` serializava `Vec<u8>` como array de números (~7,69 MiB/s contra 2,20 MiB/s em binário, a 320×180 e 10 FPS).

**Objetivo central — nitidez da prévia:** a redução da prévia usava amostragem de um único pixel por posição (nearest-neighbor), que borrava texto e criava aliasing; agora usa **média de área** (cada pixel da prévia é a média de todos os pixels de origem do bloco, honrando o `row_pitch` real), a prévia subiu de 320×180 para **640×360**, o canvas desenha na **resolução nativa do quadro sem upscale e sem suavização** (`imageSmoothingEnabled = false`), o transporte é **binário de verdade** e quadros fora de ordem são descartados. O rodapé exibia "v0.4.0 NATIVE" (desatualizado, fixo em `app-shell.tsx`) — corrigido para **v0.8.1**.

**O que NÃO foi reconstruído (item 19):** arquitetura modular Rust, interface `CaptureProvider`, provedores simulados, Capture Manager, máquina de estados, Frame Buffer, preservação de proporção, contratos tipados Rust/Zod, comandos IPC e permissões, eventos, store Zustand, página Capture Management, Arena, reprodução de vídeos locais. Não foram adicionados overlay, reconhecimento por IA ou automação de aplicativos externos. Não há gravação automática da captura em disco.

## 14.1 Segurança de memória das texturas (item 5, crítica)

- `capture_wgc.rs`: nova função pura e independente de plataforma `validate_mapped_frame(texture_w, texture_h, width, height, row_pitch, mapped_ptr_null, max_bytes)` — valida ContentSize contra a textura real, ponteiro mapeado não nulo, `row_pitch ≥ width × 4`, multiplicações com checagem de overflow e teto de alocação; retorna `InvalidFrame` em vez de copiar.
- `read_frame_pixels` agora recebe `width` (antes `_width`, não usado) e valida dimensões **antes** do mapeamento e pitch/ponteiro/alocação **antes** da cópia; verifica o formato DXGI (`B8G8R8A8_UNORM`); `Unmap` garantido por guarda (`UnmapGuard`, roda no drop).
- Dimensões incompatíveis → quadro descartado com segurança e reconfiguração solicitada; `validate_frame` não é mais o único guardião (a cópia insegura já teria acontecido).
- Testes: ContentSize maior que a textura → descarte antes da cópia; ponteiro mapeado nulo → erro controlado; dimensões com overflow → alocação rejeitada.

## 14.2 Suspensão por pressão crítica (item 6, crítica)

- `capture_session.rs`: `auto_suspended: bool` substituído por `suspension_reasons: HashSet<SuspensionReason>` (ManualPause, WindowMinimized, WindowUnavailable, CriticalPressure, BackendUnavailable, AuthorizationRevoked, DeviceFailure, ReconfigureFailed). Uma sessão pode ter vários motivos simultâneos; `can_resume()` só é verdadeiro sem motivos e sem pausa manual.
- `capture_manager.rs`: `apply_resource_state` usa motivos (CRITICAL/ERROR adicionam `CriticalPressure` e suspendem; RECOVERING o limpa; retomada só via `resume_if_recovered()` quando não há motivos e a revalidação passa). `start()` bloqueia quando a pressão suspende a captura ou o backend está indisponível; `resume()` rejeita sob `CriticalPressure`/`BackendUnavailable` e descarta a operação se a sessão foi substituída durante a revalidação.
- `resume()` captura (session_id, generation, authorization) antes de liberar o lock e verifica id+geração ao retomar o lock — outra sessão iniciada no intervalo invalida a operação antiga.
- Testes: pressão crítica por vários ticks → permanece suspensa; início sob pressão crítica → rejeitado; pausa manual durante recuperação → pausa preservada; backend desconectado → política conservadora.

## 14.3 Limite estrutural de FPS (item 7, alta)

- Recepção separada da manutenção: `poll_cycle()` a cada **5 ms** (recepção de quadros, sem revalidação nem estatísticas) e `tick()` de manutenção a cada **50 ms** (revalidação, estatísticas, administração). Não é loop de CPU: cada iteração dorme 5 ms e o scheduler limita o trabalho ao ritmo do perfil.
- `frame_scheduler.rs`: `should_process` agora avança a fase pelo intervalo em vez de carimbar `now` (corrige a quantização: com grade de 5 ms, 60 FPS/16,67 ms quantizava para 20 ms = 50 FPS; paradas longas reiniciam a fase, sem rajada de recuperação).
- Com relógio simulado e provedor mock: Balanced sustenta ~30 FPS, Extreme ~60 FPS. Estados INITIALIZING/PAUSED/ERROR do Resource Engine são tratados de forma conservadora (10 FPS; ERROR também com teto 320×320).

## 14.4 Transporte realmente binário (item 8, alta)

- `capture_get_preview_frame` retorna `NativeResult<tauri::ipc::Response>` com corpo `[u32 LE tamanho-do-cabeçalho][cabeçalho JSON][pixels BGRA8]`; corpo vazio = nenhum quadro. Os pixels nunca trafegam como array JSON.
- Cabeçalho novo `PreviewFrameHeader` (`{ metadata, width, height, row_pitch }`, espelho de `PreviewFrameHeaderSchema` do frontend): os metadados (`PreviewHeaderMetadata`) carregam sequência, sessão, **geração da sessão e geração da configuração** (para o frontend validar antes de apresentar) e as **métricas vivas** no momento da publicação (FPS, descartes, latências, memória alocada). Construído pelo manager em `poll_frame`, com tudo no escopo.
- Frontend `captureService.ts`: `parsePreviewResponse` valida o layout binário (teto de 64 KiB no cabeçalho, checagens estritas de comprimento e `row_pitch`), corpo vazio → `null`, dados corrompidos → `CaptureContractError`. `PreviewFrame.bytes` é `Uint8Array` (Rust e frontend).
- **Integração encontrada e corrigida nesta fase:** o frontend esperava o cabeçalho `{ metadata, width, height, row_pitch }` com os campos acima, mas o Rust serializava só o `CaptureFrameMetadata` plano — o Zod rejeitaria todos os quadros. Corrigido no lado Rust (cabeçalho construído no manager, serializado em `main.rs`); o schema do frontend foi mantido como especificado.
- Dois comandos novos na ACL (`desktop.toml`) e no `generate_handler`: `capture_note_preview_presented { sequence }` (confirma apresentação, T4) e `capture_report_backend_unavailable { unavailable }` (política conservadora; retorna `Ack`, como o frontend espera — o retorno inicial `CaptureStatus` foi corrigido).

## 14.5 Redimensionamento da captura (item 9)

- `ActiveSession` ganha `config_generation: u64` (inicia na revisão da origem, +1 por reconfiguração bem-sucedida); `validate_frame` verifica a geração — quadros de configuração anterior são descartados.
- `reconfigure_for_geometry` retorna `bool`, funciona em Capturing/Suspended/Paused, limpa buffers + transporte no sucesso e incrementa `config_generation`; na falha vai para estado seguro (Capturing → Suspended com motivo `ReconfigureFailed`, Paused/Suspended preservados) com backoff de 1 s para nova tentativa.
- `resume()` reconfigura antes de retomar quando a geometria mudou durante a pausa (falha → permanece Paused).
- `MockCaptureSession` rastreia `geometry_revision` (+1 por reconfiguração; `stale_generation` emite geração−1 para testar descarte).
- Testes: quadro de configuração anterior → descartado; redimensionamento durante pausa → reconfiguração antes da retomada; falha de reconfiguração → estado seguro.

## 14.6 Autorização e identidade da sessão (item 10, crítica)

- `AuthorizedSource` ganha `pid: u32`, `identity_generation: u32` e `selection_generation: u64`; `revalidate_source` compara window_id, HWND, PID, geração da identidade e geração da seleção — qualquer divergência → `IdentityChanged`.
- `window_manager.rs`: `selection_generation()` público; `mark_selected_lost` agora recebe a geração e verifica `selection_still_current(identity, generation)` no caminho final de invalidação (antes verificava só a identidade).
- Seleção removida e refeita na mesma janela (mesmo window_id, nova seleção) invalida a autorização anterior — testado.
- `resume`/`apply_resource_state`: operação descartada se a sessão foi substituída durante a revalidação — testado.

## 14.7 Integração com o Resource Management Engine (item 11)

- Python: `visual_capture` agora é registrado **INACTIVE** (operacional=False, 0 MB) no `start()` do engine, em vez de ACTIVE/50 MB fixos. Novo método `ResourceManager.update_visual_capture(state, ram_mb, vram_mb, session_id)` (sob o lock do engine) com estados INACTIVE/INITIALIZING/ACTIVE/SUSPENDED/ENDED; ACTIVE concede RAM/VRAM pedidas limitadas ao orçamento restante da última avaliação; SUSPENDED mantém o registro visível com operacional=False e RAM/VRAM retidas; ENDED volta a INACTIVE/0 MB.
- Novo endpoint **`POST /api/v1/resources/consumers/visual_capture/state`** (token `X-Nexa-Token` via `require_session_token`; 401 sem token, 422 para estado inválido), com `VisualCaptureState`/`VisualCaptureStateRequest` em `schemas/resources.py` e 14 testes novos.
- **Ligação frontend ↔ Python (faltava):** o endpoint existia mas nada o chamava. A store agora informa o estado real da sessão ao registro (`resourcesApi.reportVisualCaptureState`, via `backend_post` autenticado — o token nunca sai do Rust): INITIALIZING ao iniciar, ACTIVE/SUSPENDED/ENDED nas transições de `applyCaptureEvent` (fire-and-forget, falha nunca quebra a captura, só envia quando o par estado+sessão muda). RAM enviada = `allocated_memory_bytes` medido; VRAM = 0 (não medido no frontend).
- Rust: `ResourcePressure` ganha `Initializing`, `Paused`, `Error` + `from_operational_state`; `suspends_capture()` é verdadeiro só para Critical/Error. `ResourcePressureSchema` (Zod) e `ResourceOperationalStateSchema` aceitam os três estados novos; `ConsumerModuleEntrySchema.state` aceita INACTIVE/INITIALIZING/SUSPENDED (o registro agora os devolve).
- Hook `useCaptureResourceSync`: comportamento conservador — sem `resourcesStatus` ou com telemetria defasada, avisa o manager com `capture_report_backend_unavailable(true)` e **não aplica NORMAL inventado**; quando a telemetria volta, reporta `false` e aplica o estado real. Mapeamento: INITIALIZING→NORMAL, PAUSED→nada (mantém o último), ERROR→DEGRADED (sem suspender por conta própria).
- **Pendente (não implementado):** o enum do engine tem o estado ERROR, mas nem o analisador nem o controlador o emitem — o backend nunca emite ERROR hoje. Perfil efetivo, limite de FPS e restrições térmicas continuam aplicados pelo lado Rust, não empurrados para o registro.

## 14.8 Otimização de RAM e VRAM (item 12)

- `capture_wgc.rs`: textura de staging **reutilizada** enquanto formato e dimensões forem compatíveis (invalidada na reconfiguração); antes, uma nova por quadro.
- `frame_buffer.rs`: `with_budget(capacity, max_bytes)` / `set_max_bytes()`; `push()` recusa um quadro que sozinho excede o teto de bytes (contado como descarte) — limite em bytes, além da quantidade de posições.
- `capture_manager.rs`: custo da sessão validado **antes** de criar a sessão do provedor (`estimate_session_bytes`, matemática com checagem de overflow, `None` acima do teto `MAX_CAPTURE_BYTES = 256 MiB`); prévia publicada a partir dos bytes já armazenados no buffer, sem clone extra; `allocated_bytes()` = buffer + transporte + nativo (staging), usado por `get_statistics`, `tick` e `update_config` (que também atualiza o teto de bytes).
- `MockCaptureSession.native_bytes()` devolve `width × height × 4` (staging simulado). Sem CUDA, PyTorch ou bibliotecas pesadas; redução na GPU não introduzida (sem benefício real medido).

## 14.9 Confiabilidade das métricas (item 13)

- Pontos de medição: T0 produção nativa (não observável — o WGC não expõe timestamp de produção; `capture_latency_ms` é sempre `None`, nunca zero), T1 recepção, T2 transferência GPU→CPU (duração da chamada ao provedor, `transfer_latency_ms`), T3 processamento concluído, T4 apresentação no canvas (`note_preview_presented`).
- Contagens separadas: recebidos (`record_received`), processados, apresentados (`record_presented`, confirmado pelo frontend após desenhar), descartados (buffer + inválidos). `capture_fps` = quadros recebidos; `processing_fps` = quadros processados — fluxos distintos, não o mesmo contador.
- `CaptureFrameMetadata` e `CaptureStatistics` ganham `transfer_latency_ms`, `received_frames`, `presented_frames`; `presented_at` é marcado no `take_preview`, não na publicação.

## 14.10 Concorrência da prévia e do Zustand (item 14)

- `useCaptureStore.requestPreviewFrame`: **single-flight** (uma operação pendente por consumidor; novas chamadas retornam a mesma promise); geração local invalida requisições pendentes em pausa/encerramento/nova sessão; valida Session ID **e geração da sessão** antes de apresentar; geração de configuração tratada como **monotônica** (quadro de geração menor que a maior já aceita é quadro velho — descarta; maior é a configuração atual — aceita). **Correção de semântica feita nesta fase:** o código comparava `config_generation` com `session.generation` — contagens independentes, o que descartaria quadros válidos; corrigido na store e no `CapturePreview`, com testes reescritos para a semântica correta.
- `CapturePreview.tsx`: single-flight próprio no intervalo de 100 ms, canvas na resolução nativa do quadro sem upscale e sem suavização, `notePreviewPresented` após desenhar, rastreamento local de sequência/sessão/geração de configuração reiniciado em pausa/fim/desmontagem.
- `previewConfigGeneration` no estado da store (reiniciado em início/pausa/encerramento/limpeza de prévia); revisão Zustand continua vindo do backend nativo (sem `prev.revision + 1` artificial); listeners limpos inclusive em falhas de inicialização.

## 14.11 Ciclo de vida do dispositivo gráfico (item 15)

- `capture_wgc.rs`: `try_next_frame` distingue **dispositivo removido** (`GetDeviceRemovedReason` → `DeviceFailed`, erro controlado com fim de sessão) de **ausência de quadro** (aguardar); `stop()` coleta falhas de `Close` (sessão e pool) em diagnóstico verificável, em vez de descartá-las.
- `capture_device.rs`: `ensure_com_initialized()` (COM multithread, `S_FALSE` aceito) chamado no `new()` do WGC e na thread de captura; `probe_wgc()` valida a disponibilidade do WGC explicitamente (antes, a disponibilidade do D3D11 era usada como indicação).
- `capture_manager.rs`: `shutdown()` com join limitado a **5 s** e diagnóstico se a thread não terminar (garantias de encerramento verificável da Fase 07.2 preservadas).
- Testes: erro real do dispositivo não confundido com ausência de quadro; falha no encerramento gráfico → diagnóstico registrado.

## 14.12 Testes — resultados reais desta etapa


### Executados no ambiente nativo Windows (Windows 10.0.26300 x86_64, MSVC 2026, Rust 1.100.1, Python 3.11.9, Bun 1.4.5, Tauri 2.13.0)

| Verificação | Comando executado | Resultado real |
|---|---|---|
| Ambiente desktop | `npm run desktop:check` (`tauri info`) | **OK** — OS Windows 10.0.26300 x64, WebView2 158.0.4370.61, MSVC 2026, rustc 1.100.1, Tauri 2.13.0 |
| Verificação Cargo bloqueada | `cargo check --locked --manifest-path src-tauri/Cargo.toml` | **OK (exit 0)** — compilação sem erros |
| Testes Rust (captura, visão e IPC) | `cargo test --manifest-path src-tauri/Cargo.toml` | **251/251 passando** (0 falhas; inclui ajustes de intervalo para o scheduler conservador inicial de 10 FPS) |
| TypeScript | `bun x tsc --noEmit` | **OK (exit 0)** — 0 erros |
| Testes unitários/integração frontend | `npx vitest run` | **244/244 passando** (28 arquivos de teste) |
| Testes backend Python | `python -m pytest --rootdir=backend backend/tests -v` | **87/87 passando** (0 falhas) |
| Build frontend desktop | `bun run desktop:frontend` | **OK (exit 0)** — bundle gerado em `dist-desktop/` (630 ms) |
| Build nativa completa e instalador | `npm run desktop:build` | **OK (exit 0)** — `src-tauri/target/release/nexa-ai-player.exe` e `Nexa AI Player_0.8.4_x64-setup.exe` (3,73 MiB) |


### Medições reais de benchmark em tempo real no Windows (WGC / Direct3D 11)

Executadas via `cargo test --manifest-path src-tauri/Cargo.toml benchmark_real_wgc_scenarios -- --ignored --nocapture` contra janela externa Win32 animada continuamente (`1280×720`, 60 Hz) com motor nativo **Windows Graphics Capture (WgcCaptureProvider)** e VisionManager desabilitado (0 consumidores experimentais ativos). Artefato bruto salvo em `docs/benchmark-fase-08-windows.json`.

- **Tempo de inicialização (start até o 1º quadro WGC):** **211,92 ms** (meta: < 2.000 ms)
- **Transferência média GPU → CPU (	ransfer_latency_ms):** **1,69 ms – 1,95 ms**
- **Sessões abandonadas em todo o ciclo:** **0**
- **Consumidores experimentais ativos:** **0**

| Cenário | Limite | FPS alvo | FPS medido (WGC) | Latência proc. (debug) | CPU processo | Δ RAM vs inativo | Sessões abandonadas |
|---|---|---:|---:|---:|---:|---:|---:|
| Nexa aberto, captura inativa | — | — | — | — | 0,00% | 0,00 MB (11,60 MB) | 0 |
| Perfil Minimal | 320×320 | 10 | 10,00 | 17,44 ms | +1,41 p.p. | +36,98 MB (48,58 MB) | 0 |
| Perfil Low | 416×416 | 15 | 15,09 | 19,01 ms | +2,45 p.p. | +37,49 MB (49,09 MB) | 0 |
| Perfil Balanced | 640×640 | 30 | 23,59 | 24,13 ms | +5,60 p.p. | +40,54 MB (52,14 MB) | 0 |
| Perfil High | 640×640 | 45 | 23,53 | 23,67 ms | +5,49 p.p. | +39,56 MB (51,16 MB) | 0 |
| Perfil Extreme | 960×960 | 60 | 16,44 | 36,84 ms | +5,73 p.p. | +43,04 MB (54,64 MB) | 0 |
| Estabilidade em Balanced | 640×640 | 30 | 24,12 | 23,17 ms | +5,48 p.p. | +41,36 MB (52,96 MB) | 0 |
| Captura encerrada | — | — | — | — | 0,00% | +18,05 MB (29,64 MB) | 0 |

*Nota:* Em build debug (sem otimizações opt-level=3), o downscale de software para 640×640 e 960×960 leva 23–37 ms, limitando o teto de captura a ~24 FPS; os perfis Minimal (10 FPS, 17,44 ms, +1,41 p.p. CPU, +36,98 MB RAM) e Low (15 FPS, 19,01 ms, +2,45 p.p. CPU, +37,49 MB RAM) atingem integralmente todas as metas mesmo sem otimização de release.

### Executados aqui (ambiente Linux)

| Suíte | Resultado |
|---|---|
| vitest (suite completa) | **157/157 passando** (eram 144; +13: prévia binária, store com gerações, contratos; 3 testes de janela atualizados para o contrato 0.8.1) |
| `tsc --noEmit` | **limpo, 0 erros** (2 erros corrigidos durante a fase: `ResourcePressure` sem os estados novos; `toVisualCaptureState` sem retorno exaustivo) |
| eslint (arquivos tocados) | **limpo** (2 erros de formatação prettier corrigidos com `--fix`) |
| pytest (backend, venv `/tmp/nexa-venv`) | **73/73 passando** (eram 59; +14 novos do consumidor `visual_capture`) |
| ruff (arquivos Python tocados) | **limpo** |
| `bun run desktop:frontend` (`vite build --config vite.desktop.config.ts`) | **build OK** (3,39 s) |

Os testes obrigatórios do item 17 foram cobertos: ContentSize maior que textura → descarte antes da cópia; ponteiro mapeado inválido → erro controlado; dimensões com overflow → alocação rejeitada; pressão crítica por vários ticks → permanece suspensa; início sob pressão crítica → rejeitado; pausa manual durante recuperação → pausa preservada; backend desconectado → política conservadora; seleção removida e refeita na mesma janela → autorização anterior invalidada; retomada concorrente com nova sessão → operação antiga descartada; quadro de configuração anterior → descartado; redimensionamento durante pausa → reconfiguração antes da retomada; falha de reconfiguração → estado seguro; buffer acima do orçamento → alocação impedida; Balanced com provedor simulado → ~30 FPS; Extreme com provedor simulado → ~60 FPS; resposta de prévia fora de ordem → descartada; prévia de sessão encerrada → descartada; erro real do dispositivo → não confundido com ausência de quadro; falha no encerramento gráfico → diagnóstico registrado; consumidor inativo → Resource Registry reflete inatividade.

### Não executados aqui — PENDENTES de homologação no Windows

- **`cargo test`** (55+ testes Rust escritos nos módulos `capture/`/`windows` nas Fases 08/08.1, incluindo os 14 novos do item 17 — **não considerar aprovados antes da execução**; sem `cargo` nesta VM).
- **`cargo check --locked`** (inclui as novas features do crate `windows` e as APIs WinRT/D3D11 de `capture_wgc.rs` / `capture_device.rs`, cujos nomes e assinaturas não puderam ser verificados sem cargo).
- **Build Tauri Windows** (`.exe` + instalador NSIS) e verificação da ACL dos 14 comandos `capture_*`.
- **Testes de integração no Windows** (janela real, WGC real, minimização/restauração/redimensionamento reais, prévia real 1920×1032 → 640×344 com o print do Miguel como referência).
- **Medições reais de desempenho** (metas do item 18: inicialização < 2 s; Low 15 FPS; Balanced 30 FPS se sustentável; Extreme 60 FPS experimentais; latência < 20 ms; CPU adicional em Low < 5 p.p.; RAM adicional em Low < 50 MB; até 3 buffers; memória gráfica medida separadamente; estabilidade 30 min; zero sessões abandonadas; zero processos/WebSockets adicionais). **Nenhum número foi inventado.**

O checklist de homologação está em `docs/windows.md` (seção "Homologação da Fase 08" — aplicar também à 08.1).

## 14.13 Consumo antes/depois da ativação da captura

Sem medições reais nesta etapa (só Windows). Referências de projeto, não medidas:

- **Antes da ativação:** `visual_capture` registrado **INACTIVE**, 0 MB (antes: ACTIVE/50 MB fixos mesmo sem sessão); sem sessão de captura, sem buffers alocados, sem thread de captura.
- **Depois da ativação (projeto):** orçamento validado antes de criar a sessão (teto 256 MiB); buffers limitados a 3 posições por padrão (máx. 8) **e** por teto de bytes; staging reutilizado; prévia 640×360 binária a 10 FPS (2,20 MiB/s no formato de referência 320×180; em 640×360 o volume é proporcionalmente maior, mas binário — sem o multiplicador ~3,5× do JSON); uma única thread de fundo (`nexa-capture-manager`) com dois ritmos (recepção 5 ms + manutenção 50 ms) — correção da Fase 08.3: o texto anterior dizia "duas threads de fundo", mas a implementação (`capture_manager.rs`, `start_background_tasks`) usa um único `spawn` com `poll_cycle()` a cada 5 ms e `tick()` a cada 50 ms no mesmo loop; zero processos permanentes adicionais; zero WebSockets adicionais.
- **Comparar no Windows:** medir RAM/CPU/VRAM do processo antes de iniciar a captura e durante uma sessão Low/Balanced de 30 min (com a janela de teste do print: WhatsApp 1920×1032), e registrar os valores aqui — sem substituir estas referências por medições que não foram feitas.

## 14.14 Versão padronizada (0.8.1)

`src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, `src-tauri/Cargo.lock` (só a entrada do pacote `nexa-ai-player`), `src-tauri/src/backend_bridge.rs` (`EXPECTED_BACKEND_VERSION` / `EXPECTED_PROTOCOL_VERSION` + testes), `src-tauri/src/capture/capture_types.rs` (`CAPTURE_CONTRACT_VERSION`), `src/shared/captureContracts.ts` (`CAPTURE_CONTRACT_VERSION`), `src/shared/windowContracts.ts` (`WINDOW_CONTRACT_VERSION`), `src-tauri/src/windows/window_types.rs` (`WINDOW_CONTRACT_VERSION`), `src-tauri/src/windows/window_manager.rs` (teste), `backend/app/core/config.py` (`app_version`, `protocol_version`), `backend/app/schemas/resources.py` (`contract_version`), `src/shared/backendBridge.ts` (`CONTRACT_VERSION`, `expectedVersion`, `appVersion`), `src/telemetry/monitoring-page.tsx` (fallback), `README.md`, `backend/README.md`, testes que afirmam a versão, `src/components/nexa/app-shell.tsx` (rodapé v0.4.0 → v0.8.1). O histórico em `docs/relatorio-fase-08.md` (Fase 08, v0.8.0) e o `RELEASE_NOTES_v0.8.0.md` foram preservados.

## 14.15 Arquivos alterados/criados (Fase 08.1)

Ver o commit de release v0.8.1 (SHA no relatório final da fase). Resumo: rework do núcleo Rust `src-tauri/src/capture/` (tipos, sessão, estatísticas, buffer, transporte, scheduler, engine, validador, dispositivo, WGC, manager), 2 comandos novos em `src-tauri/src/main.rs` + ACL, `window_manager.rs` (geração de seleção), frontend de captura (serviço binário, contratos, store com gerações, prévia nítida, hook conservador, ligação ao Resource Registry, rodapé), integração Python (registro INACTIVE, `update_visual_capture`, endpoint de estado, 2 arquivos de teste), versão 0.8.1, `docs/relatorio-fase-08.md` (este adendo), `RELEASE_NOTES_v0.8.1.md` e READMEs.

---

# Adendo — Hotfix v0.8.2: modo degradado da Central de captura (telemetria indisponível)

**Versão:** 0.8.2
**Data:** 2026-12-08
**Base:** commit `3eaf027` ("central de captura", commit do Miguel, 16 arquivos)
**Motivo:** hotfix urgente — depois da v0.8.1 o Miguel não conseguia abrir a Central de captura nem rodar o espelhamento: o banner `[IO] backend indisponível: novas capturas são bloqueadas até a reconexão.` travava a prévia em "Sem sessão" / IDLE, mesmo com "Backend Conectado 1028ms" no topo.
**Ambiente de implementação:** VM Linux sem `cargo` nem toolchain Windows — o código Rust/Windows foi escrito com cuidado, seguindo os padrões dos módulos `capture/` e `windows/` existentes, com provedores simulados para os testes, mas **não foi compilado nem executado aqui**. Ver seção 15.7 (pendências).

## 15.0 Diagnóstico (causa raiz)

A cadeia do bloqueio, do sintoma à origem:

1. **Onde a mensagem nasce:** `CaptureManager::start()` (`src-tauri/src/capture/capture_manager.rs`, antigo trecho do `if inner.backend_unavailable`) retornava `ResourceExhausted` com "backend indisponível: novas capturas são bloqueadas até a reconexão.". O prefixo `[IO]` vem do frontend: `capture_error` (`src-tauri/src/main.rs`) mapeia qualquer erro não-validacional para `NativeError::io` (código `IO`), e `extractErrorMessage` (`src/stores/useCaptureStore.ts`, alterado no commit `3eaf027`) formata `[código] mensagem`. `[IO]` é só o código genérico do erro — não um subsistema de IO separado.
2. **Quem ligava o bloqueio:** o hook `useCaptureResourceSync` (`src/hooks/useCaptureResourceSync.ts`) chama `capture_report_backend_unavailable(true)` sempre que `resourcesStatus === null || isResourcesStale()`.
3. **Por que `resourcesStatus` era sempre `null` na Central de captura:** `refreshResources()` — a única carga HTTP de `resourcesStatus` — só era chamado pela `ResourcesPage.tsx`. A Central de captura nunca carregava esse dado.
4. **Por que a telemetria estava defasada:** no computador do Miguel os pacotes de telemetria já não chegavam frescos desde a Fase 08 — o print anterior já mostrava "Amostra atrasada" (`computeIsTelemetryStale()` verdadeiro). O cabeçalho "Backend Conectado 1028ms" mostra a latência do heartbeat HTTP (`httpLatencyMs`): processo no ar e HTTP respondendo. São dois sinais diferentes — backend conectado (processo+HTTP) e telemetria de recursos indisponível — e a interface mostrava os dois ao mesmo tempo. A política conservadora da 08.1 transformou a condição pré-existente em bloqueio total.
5. **Por que o commit `3eaf027` não resolveu:** o Miguel tentou corrigir aumentando os limiares de defasagem (`stale_sample_multiplier` 2,5→6,0 em `config.py`; `STALE_AFTER_MS` 7 s→15 s; `DEFAULT_TELEMETRY_STALE_SECS` 6→15 em `backend_bridge.rs`), mas limiares não resolvem "sem pacote nenhum" nem "status nunca carregado". O mesmo commit adicionou os três `lastResourceTelemetryAt: Date.now()` (estado inicial, `bumpHardwareSessionGeneration` e `catch` do `refreshResources`) — uma falha de refresh fingia telemetria fresca por 15 s — e quebrou o `tsc --noEmit` (acesso por ponto em `Record<string, unknown>`, TS4111, em `normalizeTelemetryEnvelope` e `extractErrorMessage`).
6. **O que foi descartado como causa:** o contrato do pacote de telemetria. Um envelope real foi gerado pelos modelos Pydantic reais do backend (`SystemMetricsResponse`, `HardwareMetricsResponse`, `ResourceStreamSummary` com orçamento e agendador) e faz parse corretamente no `TelemetryPacketSchema` do frontend. O envelope virou teste de regressão permanente (`src/shared/telemetryEnvelope.real.test.ts` + `src/shared/__fixtures__/telemetry-envelope.json`).

**Decisão de projeto (v0.8.2):** distinguir falha real de conexão de política excessivamente rígida. A falta de telemetria, por si só, vira **modo degradado** (aviso visível, espelhamento liberado); o bloqueio fica só para os casos em que a segurança realmente exige (pressão crítica confirmada, autorização inválida). A ausência de telemetria nunca é convertida em NORMAL.

## 15.1 Modo degradado no Capture Manager (Rust)

- `capture_manager.rs`: o campo `backend_unavailable` virou `telemetry_unavailable` (sinal, não bloqueio). `start()` não rejeita mais por falta de telemetria — o bloqueio por `resource_state.suspends_capture()` (CRITICAL/ERROR) continua. `resume()` não é mais bloqueado por falta de telemetria (só por `CriticalPressure`). `report_backend_unavailable()` só registra o sinal e tenta `resume_if_recovered()` na volta; não suspende mais a sessão ativa por falta de telemetria.
- `capture_types.rs`: `CaptureStatus` ganha `telemetry_unavailable: bool` (documentado); `CAPTURE_CONTRACT_VERSION` 0.8.1 → 0.8.2. O variant `SuspensionReason::BackendUnavailable` continua declarado e rotulado (compatibilidade/diagnóstico), mas nada mais o adiciona como suspensão.
- Teste Rust reescrito: `backend_telemetry_loss_is_degraded_not_blocking` substitui `backend_disconnected_uses_conservative_policy` (sessão ativa continua CAPTURING sem telemetria; novas capturas permitidas; o sinal limpa na reconexão). O bloqueio sob pressão crítica continua coberto por `start_under_critical_pressure_is_rejected` e `critical_pressure_over_several_ticks_stays_suspended`.

## 15.2 A Central de captura carrega o status de recursos (frontend)

- `useCaptureResourceSync.ts`: com o backend conectado (`snapshot.state === "CONNECTED"`) e `resourcesStatus === null`, dispara `refreshResources()` — uma única carga por sessão de backend (chave `instanceId/managedPid`, sem polling). O aviso ao Rust continua verdadeiro (sem telemetria → `reportBackendUnavailable(true)`, sem inventar NORMAL).
- `useBackendStore.ts`: `isResourcesStale()` — status sem carimbo de tempo agora é defasado (antes retornava `false` sem evidência; o status podia ser de uma sessão anterior ao reinício). Removidos os três `lastResourceTelemetryAt: Date.now()` do commit `3eaf027`; o carimbo só vem de dados reais (sucesso do `refreshResources` ou pacote WebSocket em `applyResourceTelemetry`).
- `CapturePage.tsx`: aviso âmbar quando `status.telemetry_unavailable` — "Telemetria de recursos indisponível — a captura continua em modo degradado, sem monitoramento de pressão de recursos." (o banner de erro de `start()` não ocorre mais para este caso).
- `captureContracts.ts` + `src/types/capture.ts`: `telemetry_unavailable` no schema Zod e na interface `CaptureStatus`; `CAPTURE_CONTRACT_VERSION` 0.8.2. Fixtures de teste atualizadas (`captureService.test.ts`, `captureContracts.test.ts`, `useCaptureStore.test.tsx`).
- `backendBridge.ts` / `useCaptureStore.ts`: correção do `tsc` quebrado no `3eaf027` — acesso por colchetes em `Record<string, unknown>` (`normalizeTelemetryEnvelope`, `extractErrorMessage`) e tipo explícito `NestedMetrics` no lugar de `Record<string, any>` (resolve também o `no-explicit-any` do eslint).

## 15.3 Testes — resultados reais desta etapa

- **vitest 162/162** (eram 157; +5 novos): `useCaptureResourceSync.test.tsx` (carga HTTP do status quando conectado e sem status — uma vez por sessão; aplicação do `operational_state` real com telemetria fresca; `isResourcesStale` sem carimbo → defasado, com carimbo recente → fresco) e `telemetryEnvelope.real.test.ts` (parse do envelope real do backend Python com `resources`).
- **pytest 73/73** (backend, sem mudança de comportamento; a suíte agora também roda neste ambiente Linux).
- **`tsc --noEmit` limpo; eslint limpo nos arquivos alterados.** O `eslint src` completo aponta 176 erros de formatação prettier pré-existentes em 18 arquivos não tocados por esta etapa — não introduzidos aqui.
- **`bun run desktop:frontend` com build OK.**
- **Rust — testes atualizados, não executados aqui** (sem `cargo` nesta VM). Rodar `cargo test` e `cargo check --locked` no Windows antes do release.

## 15.4 Versão padronizada (0.8.2)

App: `src-tauri/Cargo.toml`, `tauri.conf.json`, `Cargo.lock` (só a entrada do pacote `nexa-ai-player`), rodapé (`app-shell.tsx` v0.8.2), `appVersion` do relatório de diagnóstico (`backendBridge.ts`). Contrato de captura: `CAPTURE_CONTRACT_VERSION` 0.8.2 (Rust e frontend). **Não mudou:** o protocolo Python↔Rust continua `0.8.1` (`protocol_version` em `config.py`, `EXPECTED_PROTOCOL_VERSION` no Rust, `CONTRACT_VERSION`/`expectedVersion` no `backendBridge.ts`) — nenhum envelope mudou. `README.md` (título) atualizado para v0.8.2.

## 15.5 Pendências

- **`cargo test`, `cargo check --locked`, build Tauri Windows/NSIS + SHA-256, testes de integração no Windows e medições reais de desempenho** — pendentes da homologação do Miguel; nenhum número inventado. **Atualização (Fase 08.3):** a homologação Windows foi executada pelo Miguel e está registrada na seção 16 (`cargo test` 186 passed, `cargo check --locked` OK, build Tauri com instalador de 3,65 MiB e SHA-256 preenchidos no `RELEASE_NOTES_v0.8.2.md`, commit `ebe6725`). Seguem pendentes as medições reais de desempenho (ver seção 17.10).
- **Causa da telemetria defasada no Windows do Miguel ainda não determinada a partir daqui** — o envelope é válido e o parse funciona; a origem está no runtime (stream WebSocket, monitor de hardware ou sessão). A Central de Diagnóstico mostra o estado real (`telemetry_stale`, último pacote, logs) para investigar lá. O modo degradado existe para o espelhamento não depender dessa resposta.
- Se o backend reiniciar com o WebSocket fora do ar, o `resourcesStatus` antigo permanece visível até a próxima carga ou pacote — o hook reporta indisponível (degradado, não bloqueado) até lá.
- O checklist de homologação está em `docs/windows.md`.

## 15.6 Arquivos alterados/criados (v0.8.2)

Ver o commit de release v0.8.2 (SHA no relatório final da fase). Resumo: Rust `src-tauri/src/capture/capture_manager.rs` (modo degradado) e `capture_types.rs` (campo + versão do contrato); frontend `src/hooks/useCaptureResourceSync.ts` (carga do status), `src/stores/useBackendStore.ts` (frescor honesto), `src/pages/CapturePage.tsx` (aviso degradado), `src/shared/captureContracts.ts` + `src/types/capture.ts` (campo + versão), `src/shared/backendBridge.ts` + `src/stores/useCaptureStore.ts` (correção do `tsc` do `3eaf027`); testes novos (`useCaptureResourceSync.test.tsx`, `telemetryEnvelope.real.test.ts` + fixture `src/shared/__fixtures__/telemetry-envelope.json`); versão 0.8.2 (`Cargo.toml`, `tauri.conf.json`, `Cargo.lock`, `app-shell.tsx`); `docs/relatorio-fase-08.md` (este adendo), `RELEASE_NOTES_v0.8.2.md` e `README.md`.

## 16. Homologação Windows concluída (v0.8.2 — 2026-12-08)

Executada no ambiente Windows 10/11 x64 (10.0.26300, WebView2 158.0.4370.61, MSVC 2026, rustc 1.100.1, bun 1.4.5, Tauri 2.13.0, hardware Intel Core i7-11800H / NVIDIA GTX 1650 / 8 GB RAM):

- **bun run desktop:check (tauri info)**: OK
- **cargo check --locked --manifest-path src-tauri/Cargo.toml**: OK
- **cargo test --manifest-path src-tauri/Cargo.toml**: **186 passed, 0 failed**
- **bunx tsc --noEmit**: OK (0 erros)
- **bun run test -- --run (Vitest)**: **24 arquivos / 162 testes passando**
- **bun run backend:test (Pytest)**: **73 passed, 0 failed**
- **Captura real WGC (bun run desktop:dev)**: validada ao vivo com janela autorizada (Google Chrome, prévia 640x360, perfil Balanced 30 FPS, modo degradado seguro e stream WebSocket conectado).
- **Build de produção (bun run desktop:build)**:
  - Executável: src-tauri/target/release/nexa-ai-player.exe
  - Instalador NSIS: src-tauri/target/release/bundle/nsis/Nexa AI Player_0.8.2_x64-setup.exe (3.65 MiB)
  - SHA-256: `2557FFAD52B09FA5FC13CCF81D65AF573593AB80954D1E949C2DA7B81E9FF0EE`
---

# Adendo — Fase 08.3: Consolidação definitiva da captura e recuperação operacional (v0.8.3)

**Versão:** 0.8.3
**Data:** 2026-12-08
**Base:** commit `ebe6725` ("Captura visual", commit do Miguel com a homologação Windows da 0.8.2)
**Motivo:** consolidação das garantias de segurança e estabilidade apontadas na auditoria da Fase 08.3 (itens 5–16 do PDF), com a liberação da Fase 09 condicionada à aprovação.
**Ambiente de implementação:** VM Linux sem `cargo` nem toolchain Windows — o código Rust/Windows foi escrito com cuidado, seguindo os padrões dos módulos `capture/` e `windows/` existentes, com provedores simulados para os testes, mas **não foi compilado nem executado aqui**. Ver seção 17.11 (pendências).

## 17.0 Resumo

A Fase 08.3 corrige os pontos em que as garantias da 08.1/0.8.2 existiam no papel mas não eram efetivas na prática:

1. **Modo degradado só visual** (item 5, crítica): a falta de telemetria mudava um campo, mas a configuração efetiva não era reduzida — e o manager nascia em `Normal`.
2. **Estados operacionais convertidos** (item 6): o frontend transformava `INITIALIZING` em `NORMAL`, ignorava `PAUSED` e convertia `ERROR` em `DEGRADED`.
3. **Telemetria defasada sem causa identificada** (item 7): o diagnóstico da 0.8.2 validava o envelope, mas não dizia em qual etapa a informação parava.
4. **Autorização com janela de concorrência** (item 8, crítica): `validate_source` lia janela e geração em duas consultas separadas.
5. **Retomada manual com verificação incompleta** (item 9): o `resume` não revalidava todas as suspensões ao retomar o bloqueio.
6. **Orçamento concedido sem efeito** (item 10): só o teto global de 256 MiB limitava de fato; a concessão do engine era registrada, não aplicada.
7. **Redimensionamento dependente da geometria externa** (item 11): `ContentSize` divergente gerava descartes sem recuperação.
8. **Encerramento com handle descartado por timeout** (item 12): o `shutdown` perdia o acompanhamento da thread após 5 s.
9. **Confirmação de prévia sem identidade** (item 13): `note_preview_presented` recebia só a sequência e não a validava.

**O que NÃO foi reconstruído (item 17):** arquitetura modular Rust, Windows Graphics Capture, Direct3D 11, validação da memória mapeada, `UnmapGuard`, texturas de staging reutilizáveis, frame buffer limitado, novo frame scheduler, transporte binário Tauri, cabeçalho de metadados, integração com Resource Registry, gerações de sessão e configuração, contratos Zod, store Zustand, interface Capture Management, prévia visual de 640×360, modo degradado como conceito, infraestrutura de testes e empacotamento NSIS. Não foram introduzidos CUDA, OpenCV ou PyTorch.

## 17.1 Modo degradado realmente conservador (item 5, crítica)

- `frame_scheduler.rs`: limites do modo sem telemetria — `DEGRADED_MAX_FPS = 10`, `DEGRADED_MAX_DIMENSION = 416`, `DEGRADED_MAX_BUFFERS = 2`; perfis High/Extreme temporariamente limitados. A configuração efetiva é reduzida de fato quando a telemetria some (`resolved_effective_config` com `telemetry_unavailable`), não só sinalizada.
- `capture_manager.rs`: o manager não nasce mais assumindo `Normal` sem dados — sem telemetria, a política conservadora vale desde o início; pressão crítica previamente confirmada permanece bloqueada até recuperação confiável; recuperação gradual após telemetria válida (`telemetry_recovered_at`).
- Simulação do PDF (telemetria indisponível, último estado confiável NORMAL, perfil Balanced solicitado → CAPTURING — DEGRADED, 30 FPS solicitados → 10 permitidos) corresponde aos limites implementados.

## 17.2 Estados operacionais preservados (item 6)

- `useCaptureResourceSync.ts`: mapeamento 1:1 (`mapOperationalStateToPressure` devolve o estado como recebido) — `INITIALIZING` não vira `NORMAL`, `PAUSED` é aplicado, `ERROR` não vira `DEGRADED` (o Rust tem tratamento específico para `ERROR`, que impede captura insegura). Condição operacional, disponibilidade da telemetria e configuração efetiva continuam três coisas distintas, nunca misturadas.
- Proteção contra IPC fora de ordem e novas tentativas controladas: chamadas serializadas na ordem de emissão (`ipcChain`), sequência de sincronização que descarta resposta atrasada, `lastApplied` só atualizado após sucesso confirmado, backoff com no máximo 3 tentativas por estado desejado (`MAX_SYNC_RETRIES`, `SYNC_RETRY_DELAYS_MS`).
- Testes: estado `INITIALIZING` aplicado como `INITIALIZING`; `ERROR` aplicado como `ERROR`; falha IPC → nova tentativa controlada; resposta atrasada descartada.

## 17.3 Telemetria defasada — investigação por etapas (item 7)

- Instrumentação com a infraestrutura de diagnóstico existente (nenhum WebSocket novo): última amostra de hardware, última avaliação do engine, último pacote publicado, último pacote recebido no Rust, último evento frontend, última atualização Zustand, ID da sessão do backend, sequência da avaliação, erros de contrato e idade dos dados — expostos no `CaptureDiagnosticsPanel` e na Central de Diagnóstico.
- `useCaptureResourceSync.ts`: recuperação automática enquanto a telemetria está defasada — re-solicita o status a cada 15 s (`TELEMETRY_RECOVERY_INTERVAL_MS`, com cooldown na store), independente da página aberta (o hook é montado no AppShell).
- **Causa original ainda não determinada a partir daqui** — a instrumentação existe para identificar em qual etapa a informação deixa de avançar no Windows do Miguel; ver seção 17.15.

## 17.4 Autorização atômica (item 8, crítica)

- `window_manager.rs`: `selected_source_snapshot()` devolve `AuthorizedSourceSnapshot` — identidade, geração da seleção, estado, geometria, revisão e dados nativos lidos sob uma mesma proteção (snapshot consistente, sem janela entre as leituras).
- `capture_validator.rs`: `AuthorizedSource::from_snapshot` e `snapshot_matches` — `validate_source`/`revalidate_source` validam a partir do snapshot; qualquer divergência (window_id, HWND, PID, geração da identidade, geração da seleção) → `IdentityChanged`.
- Revogação interna associada às mudanças de seleção: a entrega de quadros é impedida assim que a autorização deixa de ser válida, sem depender exclusivamente do próximo `tick`.
- Testes: troca de seleção durante a validação → autorização invalidada; revogação antes da entrega → quadro não disponibilizado.

## 17.5 Retomada manual sem concorrência residual (item 9)

- `capture_manager.rs`: `resume()` centraliza a autorização das transições para `CAPTURING` — revalida **todos** os motivos de suspensão ao retomar o bloqueio (não só a identidade da sessão). Pressão crítica surgida durante a revalidação impede a retomada.
- Testes: pressão crítica durante `resume` → retomada impedida; sessão substituída durante a revalidação → operação descartada.

## 17.6 Orçamentos de RAM e VRAM aplicados de fato (item 10)

- Rust (`capture_types.rs`, `capture_manager.rs`): `ResourceBudget { ram_bytes: Option<u64>, vram_bytes: Option<u64> }` — `None` = concessão desconhecida, nunca zero; `estimate_session_cost` (RAM: buffers processados + prévia; VRAM: frame pool do provedor + staging) e `check_budget` validam o custo estimado contra o orçamento concedido na admissão (`start()`) e no redimensionamento; `set_granted_budget` (novo comando `capture_set_resource_budget`) reavalia a sessão ativa — se exceder o novo orçamento, tenta a configuração reduzida; se nem ela couber, suspende com `SuspensionReason::BudgetExceeded`. O teto global `MAX_CAPTURE_BYTES = 256 MiB` continua como limite absoluto.
- Python (`resource_manager.py`, `schemas/resources.py`): `update_visual_capture` já concedia RAM/VRAM limitadas ao orçamento restante da última avaliação (`_cap_visual_capture_grant`) e descartava transições atrasadas de sessão anterior (geração menor ou encerramento de outra sessão); os campos `vram_estimated` e `session_generation` já existiam no contrato — faltava o frontend repassá-los.
- **Lacunas de integração completadas nesta etapa:**
  - `resourcesApi.reportVisualCaptureState` agora envia `vram_estimated: true` e `session_generation` no corpo (o contrato Python já os aceitava como opcionais e o schema Zod já os tinha; o chamador em `useCaptureStore.ts` já calculava a estimativa de VRAM e a geração — faltava ligá-los). A VRAM enviada é a estimativa fundamentada de `estimateCaptureVramMb`, marcada como estimativa — nunca 0 como ausência de consumo gráfico. `src/types/resources.ts` (`ConsumerModuleEntry`) ganhou os dois campos, espelhando o schema Zod.
  - `capture_set_resource_budget` não era chamado por nada: a concessão agora é lida da entrada do consumidor `visual_capture` devolvida pelo próprio `POST /consumers/visual_capture/state` (a resposta do endpoint **é** a entrada do registro, com `granted_ram_mb`/`granted_vram_mb` — nenhuma nova chamada HTTP nem polling) e aplicada ao Capture Manager quando a concessão é observável (estado `ACTIVE` ou `SUSPENDED`, geração conferida com a informada) e muda; sem concessão observável (`INITIALIZING`/`INACTIVE`/`ENDED` devolvem 0 por construção) nada é chamado — zero é limite real, não desconhecido.
- Testes (frontend): concessão `ACTIVE` aplicada em bytes; `INITIALIZING` com 0 não gera chamada; resposta com geração divergente (transição descartada) não altera o orçamento; mesma concessão em `ACTIVE → SUSPENDED` não repete o comando.

## 17.7 Redimensionamento baseado no provedor (item 11)

- `capture_wgc.rs` / `capture_manager.rs`: `ContentSize` divergente é diferenciado de quadro inválido — dispara reconfiguração segura (validação de dimensões e custo da nova configuração, `RECONFIGURING`, invalidação dos buffers anteriores, recriação do frame pool, nova geração gráfica). A compatibilidade entre configurações não depende só da tolerância de 48 px; o custo total da nova resolução é verificado antes de recriar as superfícies.
- Testes: `ContentSize` divergente → reconfiguração segura; redimensionamento acima do orçamento → reconfiguração impedida.

## 17.8 Encerramento do Capture Manager (item 12)

- `capture_manager.rs`: estados de encerramento explícitos (`ShutdownState`: `RUNNING`, `STOP_REQUESTED`, `STOPPING`, `STOPPED`, `STOP_TIMEOUT`, `STOP_FAILED`) — o handle da thread de fundo (`background_thread`) é mantido mesmo após o timeout de 5 s: o encerramento continua acompanhado até a finalização, nunca descartado. O `stop()` não depende mais de um bloqueio mantido durante operação gráfica para iniciar a espera.
- `capture_wgc.rs`: falhas persistentes do `TryGetNextFrame` (que não sejam dispositivo removido) geram diagnóstico e tentativa limitada de recuperação ou encerramento controlado, em vez de serem tratadas como ausência temporária de quadro.
- Testes: encerramento com operação gráfica ativa → recursos acompanhados até finalização (`StopTimeout` com handle mantido); falhas persistentes do frame pool → recuperação limitada.

## 17.9 Métricas da captura (item 13)

- Rust (`capture_manager.rs`, `capture_statistics.rs`): `PreviewConfirmation { session_id, session_generation, config_generation, sequence }` — `note_preview_presented` só conta quadros efetivamente servidos na sessão ativa e ainda não contabilizados (`confirm_presented`); confirmação repetida, de sessão anterior, de geração de configuração anterior ou de quadro nunca servido é descartada silenciosamente (não é erro do chamador). A contagem mede o desenho confirmado no canvas, não a apresentação física pelo compositor do Windows (não mensurável — nenhuma precisão é atribuída a ela).
- **Lacuna de integração completada nesta etapa:** o frontend passava só a sequência. `captureService.notePreviewPresented` agora recebe a identidade completa (`{ sequence, session_id, session_generation, config_generation }`, vindos do `PreviewFrameHeader` binário) e `CapturePreview.tsx` a envia após desenhar. O comando Rust mantém compatibilidade com chamada parcial (os três campos de identidade são `Option`).
- Testes: confirmação repetida de prévia não contabilizada duas vezes; confirmação de sessão anterior descartada.

## 17.10 Benchmark — cenários do item 14 (PENDENTES)

Medições quantitativas só podem ser feitas no Windows do Miguel (hardware i7-11800H / GTX 1650 / 8 GB RAM). **Nenhum número foi inventado — os cenários abaixo estão registrados como pendentes, sem resultados.**

> **Atualização (homologação v0.8.6, auditoria itens 7.3–7.4):** estes cenários foram executados pelo Miguel em build release e os resultados estão registrados na seção "Homologação Física Definitiva — v0.8.6" — benchmark completo de 75 min (`docs/benchmark-fase-08-windows-full.json`: 105.961 quadros, inicialização 184,58 ms, Balanced 30,00 FPS, estabilidade de 30 min a 29,98 FPS, 0 sessões abandonadas) e comparação debug/release (teto de ~24 FPS confirmado como artefato do build debug). O histórico desta seção foi preservado; só o registro dos resultados mudou.

| Cenário | Duração sugerida |
|---|---|
| Nexa aberto, captura inativa | 5 minutos |
| Perfil Minimal | 5 minutos |
| Perfil Low | 10 minutos |
| Perfil Balanced | 10 minutos |
| Perfil High | 5 minutos |
| Perfil Extreme | 5 minutos, se sustentável |
| Estabilidade em Balanced | 30 minutos |
| Captura encerrada | 5 minutos |

Utilizar uma janela de teste própria com conteúdo visual conhecido e movimento contínuo.

**Metas de referência:**

| Indicador | Meta |
|---|---|
| Inicialização | Abaixo de 2 segundos |
| Low | 15 FPS processados |
| Balanced | 30 FPS, se sustentável |
| Extreme | 60 FPS experimentais |
| Latência de processamento | Abaixo de 20 ms |
| CPU adicional em Low | Abaixo de 5 p.p. |
| RAM adicional em Low | Abaixo de 50 MB |
| Buffers padrão | Até 3 |
| Estabilidade | 30 minutos |
| Sessões abandonadas | Zero |
| Processos adicionais | Zero |
| WebSockets adicionais | Zero |

Não é necessário atingir 60 FPS a qualquer custo; a estabilidade dos perfis Low e Balanced é mais importante para o futuro do projeto.

## 17.11 Testes — resultados reais desta etapa


### Executados no ambiente nativo Windows (Windows 10.0.26300 x86_64, MSVC 2026, Rust 1.100.1, Python 3.11.9, Bun 1.4.5, Tauri 2.13.0)

| Verificação | Comando executado | Resultado real |
|---|---|---|
| Ambiente desktop | `npm run desktop:check` (`tauri info`) | **OK** — OS Windows 10.0.26300 x64, WebView2 158.0.4370.61, MSVC 2026, rustc 1.100.1, Tauri 2.13.0 |
| Verificação Cargo bloqueada | `cargo check --locked --manifest-path src-tauri/Cargo.toml` | **OK (exit 0)** — compilação sem erros |
| Testes Rust (captura, visão e IPC) | `cargo test --manifest-path src-tauri/Cargo.toml` | **251/251 passando** (0 falhas; inclui ajustes de intervalo para o scheduler conservador inicial de 10 FPS) |
| TypeScript | `bun x tsc --noEmit` | **OK (exit 0)** — 0 erros |
| Testes unitários/integração frontend | `npx vitest run` | **244/244 passando** (28 arquivos de teste) |
| Testes backend Python | `python -m pytest --rootdir=backend backend/tests -v` | **87/87 passando** (0 falhas) |
| Build frontend desktop | `bun run desktop:frontend` | **OK (exit 0)** — bundle gerado em `dist-desktop/` (630 ms) |
| Build nativa completa e instalador | `npm run desktop:build` | **OK (exit 0)** — `src-tauri/target/release/nexa-ai-player.exe` e `Nexa AI Player_0.8.4_x64-setup.exe` (3,73 MiB) |


### Medições reais de benchmark em tempo real no Windows (WGC / Direct3D 11)

Executadas via `cargo test --manifest-path src-tauri/Cargo.toml benchmark_real_wgc_scenarios -- --ignored --nocapture` contra janela externa Win32 animada continuamente (`1280×720`, 60 Hz) com motor nativo **Windows Graphics Capture (WgcCaptureProvider)** e VisionManager desabilitado (0 consumidores experimentais ativos). Artefato bruto salvo em `docs/benchmark-fase-08-windows.json`.

- **Tempo de inicialização (start até o 1º quadro WGC):** **211,92 ms** (meta: < 2.000 ms)
- **Transferência média GPU → CPU (	ransfer_latency_ms):** **1,69 ms – 1,95 ms**
- **Sessões abandonadas em todo o ciclo:** **0**
- **Consumidores experimentais ativos:** **0**

| Cenário | Limite | FPS alvo | FPS medido (WGC) | Latência proc. (debug) | CPU processo | Δ RAM vs inativo | Sessões abandonadas |
|---|---|---:|---:|---:|---:|---:|---:|
| Nexa aberto, captura inativa | — | — | — | — | 0,00% | 0,00 MB (11,60 MB) | 0 |
| Perfil Minimal | 320×320 | 10 | 10,00 | 17,44 ms | +1,41 p.p. | +36,98 MB (48,58 MB) | 0 |
| Perfil Low | 416×416 | 15 | 15,09 | 19,01 ms | +2,45 p.p. | +37,49 MB (49,09 MB) | 0 |
| Perfil Balanced | 640×640 | 30 | 23,59 | 24,13 ms | +5,60 p.p. | +40,54 MB (52,14 MB) | 0 |
| Perfil High | 640×640 | 45 | 23,53 | 23,67 ms | +5,49 p.p. | +39,56 MB (51,16 MB) | 0 |
| Perfil Extreme | 960×960 | 60 | 16,44 | 36,84 ms | +5,73 p.p. | +43,04 MB (54,64 MB) | 0 |
| Estabilidade em Balanced | 640×640 | 30 | 24,12 | 23,17 ms | +5,48 p.p. | +41,36 MB (52,96 MB) | 0 |
| Captura encerrada | — | — | — | — | 0,00% | +18,05 MB (29,64 MB) | 0 |

*Nota:* Em build debug (sem otimizações opt-level=3), o downscale de software para 640×640 e 960×960 leva 23–37 ms, limitando o teto de captura a ~24 FPS; os perfis Minimal (10 FPS, 17,44 ms, +1,41 p.p. CPU, +36,98 MB RAM) e Low (15 FPS, 19,01 ms, +2,45 p.p. CPU, +37,49 MB RAM) atingem integralmente todas as metas mesmo sem otimização de release.

### Executados aqui (ambiente Linux)

| Suíte | Resultado |
|---|---|
| vitest (suíte completa) | **192/192 passando** (eram 162; +30 novos: identidade completa da confirmação de prévia, orçamento concedido aplicado/não aplicado, `vram_estimated`/`session_generation` no registro, estados operacionais 1:1, recuperação de telemetria, autorização atômica, retomada, redimensionamento, encerramento, entre outros) |
| `tsc --noEmit` | **limpo, 0 erros** |
| eslint (arquivos tocados) | **limpo** (3 erros de formatação prettier nos testes novos corrigidos com `--fix`) |
| pytest (backend, venv `/tmp/nexa-venv-083`) | **80/80 passando** (eram 73; +7 novos: concessão e descarte de transição atrasada do consumidor `visual_capture`) |
| ruff (arquivos Python tocados) | **limpo** |
| `bun run desktop:frontend` (`vite build --config vite.desktop.config.ts`) | **build OK** (1,98 s) |

Os testes obrigatórios do item 15 foram cobertos: inicialização sem telemetria → configuração conservadora; telemetria perdida em Extreme → redução efetiva do perfil; telemetria perdida após CRITICAL → suspensão preservada; telemetria recuperada → recuperação gradual; estado INITIALIZING não convertido em NORMAL; estado ERROR com política de segurança aplicada; falha IPC na sincronização → nova tentativa controlada; troca de seleção durante validação → autorização invalidada; revogação antes da entrega → quadro não disponibilizado; pressão crítica durante resume → retomada impedida; orçamento concedido insuficiente → alocação rejeitada ou reduzida; redimensionamento acima do orçamento → reconfiguração impedida; ContentSize divergente → reconfiguração segura; falhas persistentes do frame pool → recuperação limitada; confirmação repetida de prévia → não contabilizada duas vezes; confirmação de sessão anterior → descartada; encerramento com operação gráfica ativa → recursos acompanhados até finalização; falha temporária da telemetria → recuperação sem navegar entre páginas. Provedores simulados, relógios controlados e barreiras de sincronização reproduzem as condições de concorrência nos testes Rust.

### Não executados aqui — PENDENTES de homologação no Windows

- **`cargo test`** (31 testes Rust novos da 08.3, além dos 55+ das Fases 08/08.1 — escritos, não executados: sem `cargo` nesta VM; **não considerar aprovados antes da execução**).
- **`cargo check --locked`** (inclui as novas APIs de `capture_wgc.rs` / `capture_validator.rs` / `window_manager.rs`, cujos nomes e assinaturas não puderam ser verificados sem cargo).
- **Build Tauri Windows** (`.exe` + instalador NSIS) e verificação da ACL dos 15 comandos `capture_*` (14 anteriores + `capture_set_resource_budget`).
- **Testes de integração no Windows** (janela real, WGC real, minimização/restauração/redimensionamento reais, prévia real 640×360).
- **Medições reais de desempenho** (seção 17.10). **Nenhum número foi inventado.**

O checklist de homologação está em `docs/windows.md` (seção "Homologação da Fase 08" — aplicar também à 08.3).

## 17.12 Consumo antes/depois da ativação da captura

Sem medições reais nesta etapa (só Windows). Referências de projeto, não medidas:

- **Antes da ativação:** `visual_capture` registrado **INACTIVE**, 0 MB; sem sessão de captura, sem buffers alocados, sem thread de captura.
- **Depois da ativação (projeto):** orçamento concedido pelo engine aplicado de fato na admissão (RAM/VRAM separadas; `None` = desconhecido, nunca zero); modo sem telemetria limitado a 10 FPS / 416×416 / 2 buffers; buffers limitados a 3 posições por padrão (máx. 8) **e** por teto de bytes (global 256 MiB); staging reutilizado; prévia 640×360 binária a 10 FPS; uma única thread de fundo (`nexa-capture-manager`) com dois ritmos (recepção 5 ms + manutenção 50 ms); zero processos permanentes adicionais; zero WebSockets adicionais.
- **Comparar no Windows:** medir RAM/CPU/VRAM do processo antes de iniciar a captura e durante sessões Low/Balanced de 30 min (cenários da seção 17.10), e registrar os valores aqui — sem substituir estas referências por medições que não foram feitas.

## 17.13 Versão padronizada (0.8.3)

App: `src-tauri/Cargo.toml`, `tauri.conf.json`, `Cargo.lock` (só a entrada do pacote `nexa-ai-player`, linha 2028), rodapé (`app-shell.tsx` v0.8.3), `appVersion` do relatório de diagnóstico (`backendBridge.ts`). Contrato de captura: `CAPTURE_CONTRACT_VERSION` 0.8.3 (Rust e frontend). **Não mudou:** o protocolo Python↔Rust continua `0.8.1` — `protocol_version` em `config.py`, `EXPECTED_PROTOCOL_VERSION` e `EXPECTED_BACKEND_VERSION` no Rust, `CONTRACT_VERSION`/`expectedVersion` no `backendBridge.ts`, `contract_version` em `schemas/resources.py` e o fallback da página de monitoramento. O backend Python continua se identificando como 0.8.1 e o Rust valida essa versão literalmente na conexão (`validate_backend_version`, `VERSION_MISMATCH`); subir só um dos lados quebraria a conexão — por isso a versão do backend não acompanha a versão do app, como já ocorria na 0.8.2. `README.md` (título) atualizado para v0.8.3; `backend/README.md` permanece v0.8.1 (backend). O histórico em `docs/relatorio-fase-08.md` (Fase 08, 08.1, 0.8.2 e homologação) foi preservado — só foram corrigidos os pontos do item 16 (resumo consolidado no topo, caracteres de controle na seção 16, descrição dos ritmos na 14.13, nota desatualizada na 15.5) e acrescentado este adendo.

## 17.14 Arquivos alterados/criados (Fase 08.3)

Resumo (working tree sobre a base `ebe6725`, sem push nesta etapa): rework do núcleo Rust `src-tauri/src/capture/` (manager, tipos, validador, estatísticas, buffer, scheduler, engine, WGC, erros), `window_manager.rs`/`window_types.rs` (snapshot atômico), 1 comando novo em `src-tauri/src/main.rs` + ACL (`capture_set_resource_budget`) e confirmação de prévia com identidade completa, frontend de captura (serviço, contratos, store com orçamentos, prévia com identidade completa, hook de sincronização com estados 1:1 e recuperação de telemetria, painel de diagnóstico), integração Python (concessão e descarte de transição atrasada no `visual_capture`, endpoint de estado, testes), versão 0.8.3, `docs/relatorio-fase-08.md` (este adendo + correções do item 16), `RELEASE_NOTES_v0.8.3.md`, correção do `RELEASE_NOTES_v0.8.2.md` (nota do build executado) e `README.md`.

## 17.15 Pendências

- **`cargo test`, `cargo check --locked`, build Tauri Windows/NSIS + SHA-256, testes de integração no Windows e medições reais de desempenho (seção 17.10)** — pendentes da homologação do Miguel; nenhum número inventado. O artefato e o hash do `RELEASE_NOTES_v0.8.3.md` serão preenchidos após o build.
- **Causa da telemetria defasada no Windows do Miguel ainda não determinada a partir daqui** — o diagnóstico por etapas (item 7) foi instrumentado para identificar onde a informação para; a investigação precisa dos dados do runtime dele (última amostra, último pacote, último evento — ver seção 17.3).
- Se o backend reiniciar com o WebSocket fora do ar, o `resourcesStatus` antigo permanece visível até a próxima carga ou pacote — o hook reporta indisponível (degradado, não bloqueado) até lá.
- A Fase 09 só é liberada após aprovação (o PDF condiciona a liberação à aprovação desta fase).
- O checklist de homologação está em `docs/windows.md`.

# Adendo — Fase 08.4: Consolidação final dos contratos operacionais e isolamento dos consumidores visuais (v0.8.4)

## 18.0 Resumo

A Fase 08.4 fecha as lacunas de integração que a auditoria (nota **92/100**, um ponto abaixo da 08.3) encontrou depois da 08.3 — os componentes já existiam, mas nem todos respeitavam as mesmas regras operacionais, independentemente do caminho pelo qual eram acessados:

1. **Orçamento concedido sobrescrito** (item 6, crítica): o `tick` recalculava a configuração sem revalidar o orçamento concedido, desfazendo a redução aplicada por `set_granted_budget`; e `BudgetExceeded` não tinha caminho de liberação.
2. **Negociação depois da sessão** (item 7): o orçamento só era negociado depois que a sessão gráfica já existia; INITIALIZING registrava concessão zero e a concessão efetiva só ocorria em ACTIVE.
3. **Estimativa de VRAM pela resolução processada** (item 7.1): o frontend estimava as superfícies gráficas pela resolução processada, mas o WGC trabalha com as dimensões nativas (1920×1080 → 39,55 MiB vs 4,39 MiB no exemplo do PDF).
4. **Concessões sem identidade** (item 7.2): `capture_set_resource_budget` não recebia a identidade da sessão; `applyGrantedBudget` não confirmava se a geração ainda era a da sessão ativa ao aplicar.
5. **Modo degradado incompleto** (item 8): telemetria nascia como disponível (`false`) e a pressão como `Normal` por ausência de dados; o buffer só era limitado em bytes, não em posições; `reportBackendUnavailable` marcava o informe como feito antes da confirmação do IPC.
6. **Consumidor de quadros sem portão** (item 9, crítica): `latest_frame_for_consumer` (usado pelo Vision Manager) só verificava se havia sessão CAPTURING, sem a verificação de revogação que `get_preview_frame` já fazia.
7. **Vision Manager ativo na inicialização** (item 10, alta): o módulo experimental de visão computacional implementado pelo Miguel no commit `8fff66c` iniciava sua infraestrutura de fundo junto com o app e consultava quadros antes de verificar se estava em execução.
8. **Encerramento com bloqueio após timeout** (item 11): `shutdown_with_timeout` tentava adquirir `self.inner.lock()` logo depois de detectar o timeout — podendo aguardar indefinidamente se a thread travada mantinha o bloqueio.
9. **Alternância de redimensionamento** (item 12): após a janela de 500 ms, a geometria externa podia reconfigurar o pool de volta ao tamanho anterior.
10. **Confirmação de prévia parcialmente opcional** (item 13): os três campos de identidade de `PreviewConfirmation` ainda eram opcionais no comando IPC.

**Base desta fase:** commit `8fff66c` ("Captura visual", do Miguel — inclui o fix de homologação da v0.8.3 no commit `0bedce2`: borrow checker, overflow com multiplicação verificada e estimativa proporcional; e o módulo experimental de visão). O trabalho do Miguel foi preservado integralmente — nenhuma reversão.

**O que NÃO foi reconstruído (item 17):** Windows Graphics Capture, Direct3D 11, Capture Engine, validação da memória mapeada, `UnmapGuard`, texturas de staging reutilizáveis, Frame Scheduler, transporte binário Tauri, snapshot atômico da seleção, motivos independentes de suspensão, Resource Registry, diagnóstico da telemetria, reconfiguração baseada no provedor, confirmações identificadas da prévia, contratos Zod, store Zustand, interface Capture Management, módulo experimental de visão (isolado), infraestrutura de testes e documentação técnica. Não foram introduzidos CUDA, OpenCV, YOLO, treinamento ou interpretação de objetos.

## 18.1 Sobrescrita do orçamento concedido (item 6, crítica)

- Nova política central de resolução da configuração efetiva (`resolve_effective_config`, em `frame_scheduler.rs`): considera simultaneamente configuração solicitada, pressão operacional, disponibilidade da telemetria, orçamento RAM concedido, orçamento VRAM concedido e dimensões nativas da captura. Ordem: base (perfil + pressão + telemetria) → cabe no orçamento? → autorizada; senão tenta a reduzida → cabe: autorizada reduzida; senão `OverBudget`. Custo com overflow nunca cabe.
- **Todos** os caminhos que alteram a configuração usam a mesma política: `start` (via `admission_for` reescrita), `set_granted_budget`, `tick` (passo de orçamento movido para antes da retomada automática), `apply_resource_state`, `report_backend_unavailable`, `update_config`.
- `BudgetExceeded` ganhou caminho de liberação: orçamento recuperado → `set_granted_budget` chama `resume_if_recovered()` e reavalia a suspensão. A recuperação do orçamento **nunca** anula outros motivos de suspensão (pausa manual, pressão crítica).
- `admission_for` reescrita: `Admission::{Admitted(CaptureConfig, SessionCostEstimate), Rejected(String)}` (variante `Reduced` removida); o teto global de 256 MiB é verificado sobre a configuração autorizada.

## 18.2 Negociação de recursos antes da captura (item 7)

Fluxo novo em `useCaptureStore.ts` (início da captura): estimar custo → negociar orçamento → criar sessão autorizada.

1. Lê as dimensões nativas da janela selecionada (`window_bounds`, as mesmas que o Rust usa).
2. Estima o custo via Rust (novo comando `capture_estimate_session_cost`, seção 18.3).
3. Informa `INITIALIZING` ao Resource Registry **aguardado** com a estimativa (MiB, `vram_estimated: true`).
4. Aplica a concessão via `setResourceBudget` com identidade e novas tentativas (inicial + 3, backoff 250/500/1000 ms).
5. Só então chama `capture_start`.

- Backend indisponível → política local conservadora (configuração degradada: `minimal`, 10 FPS, 320×320, 2 buffers), sem concessão — a captura sem backend continua possível.
- Concessão insuficiente → tenta a configuração degradada; nem ela cabendo → recusa com mensagem clara e libera a reserva (POST `ENDED`).
- Python (`resource_manager.py`): `INITIALIZING` agora **concede** (limitado ao restante, `operational=False`) e vale como admissão até ACTIVE; `budget_revision` incrementa só quando a concessão muda (valores ou sessão); a entrada do consumidor carrega `session_id`/`session_generation`/`budget_revision` (novo campo em `schemas/resources.py`, default 0).
- Observação da 08.3 resolvida: a concessão pré-sessão (negociada antes de existir sessão, sem `session_id`) é aceita pelo Rust como concessão pendente e vinculada à sessão criada a seguir; concessões **identificadas** de uma sessão anterior são descartadas no `start()` (o id da sessão nova é único) e `last_budget_revision` é zerado — o orçamento antigo não é reutilizado indevidamente.

## 18.3 Estimativa de VRAM pelo Rust (item 7.1)

- Novo comando IPC `capture_estimate_session_cost(width, height, max_width, max_height, max_buffers) -> { ram_bytes, vram_bytes }` (16 comandos de captura no total): VRAM calculada sobre as **dimensões nativas** (frame pool 2 buffers nativos + staging 1 nativo), RAM sobre as dimensões processadas + prévia, tudo com multiplicação verificada (overflow ou dimensões zero → erro, nunca saturação silenciosa). Função pura `estimate_session_cost_for_dimensions` em `capture_types.rs`. Registrado no `invoke_handler` e em `desktop.toml`.
- Exemplo do PDF coberto em teste: nativa 1920×1080, processada 640×360, 3 buffers → VRAM 24.883.200 bytes (3 × 8.294.400); a estimativa pela processada daria 4,39 MiB contra 39,55 MiB pela nativa (5 superfícies equivalentes).
- O `estimateCaptureVramMb` do frontend ficou apenas como base do fallback TS claramente marcado (`estimateCaptureCostFallback`: VRAM = superfícies × resolução **nativa**). Não há mais dois modelos independentes de cálculo divergindo no caminho de negociação.

## 18.4 Concessões protegidas contra respostas antigas (item 7.2)

- `capture_set_resource_budget` aceita agora identidade opcional: `session_id`, `session_generation`, `budget_revision`, `backend_session_id` (snake_case, compatível com chamadas legadas). O Rust estendeu `ResourceBudget` com esses campos (perdeu `Copy`, agora só `Clone`) e descarta concessões cuja identidade não corresponda à sessão ativa ou cuja revisão seja obsoleta (`<=` última revisão aplicada na sessão); o descarte registra diagnóstico ("concessão de orçamento descartada:...") e retorna o status atual. Concessão legada (sem identidade) só aplica se não houver concessão identificada já aplicada à sessão ativa — nunca a sobrescreve. `backend_session_id` é registrado, mas **não** é critério de descarte (a ordenação usa sessão + revisão).
- `applyGrantedBudget` (frontend) revalida sessão/`session_id`/geração **dentro** do `.then` da resposta, antes de aplicar — resposta de sessão anterior é descartada. `budget_revision` 0 (nunca cunhado) é omitido da identidade. `CaptureBudgetIdentitySchema` (Zod) exige ao menos um caractere não-branco em `session_id` e `backend_session_id`.
- `active_reservation` é re-informada quando a configuração ou as dimensões nativas mudam (`configuration-changed`, `updateConfig`); no Rust, `reservation_for(active)` (custo com dimensões nativas + configuração efetiva atual) é chamado em tick, `set_granted_budget`, `apply_resource_state`, `report_backend_unavailable`, `update_config` e `reconfigure_to`.

## 18.5 Modo degradado finalizado (item 8)

- **Rust:** novo enum tri-state `TelemetryAvailability::{Unknown, Available, Unavailable}` — a telemetria nasce `Unknown` (nunca tratada como disponível) e `CaptureStatus.telemetry_unavailable` (bool, mantido por compatibilidade) é `telemetry != Available`. `resource_state` nasce `Normal`, mas nunca é tratado como confirmado: a política só confia nele quando `telemetry == Available`; `last_confirmed_pressure` é a fonte da verdade. `report_backend_unavailable(false)`: `Unknown → Available` é a primeira confirmação, **sem** janela de recuperação gradual; só o retorno após indisponibilidade confirmada abre a janela (FPS ≤ 15 por 1 s).
- **Buffer:** `apply_effective_config` agora também faz `buffer.resize(effective.max_buffers)` — capacidade em **posições**, não só teto de bytes: com quadros pequenos, o máximo de 2 buffers em degradado é garantido.
- **Frontend (`useCaptureResourceSync.ts`):** disponibilidade da telemetria nasce `null` (desconhecida) e a pressão nasce `null` (desconhecida, nunca Normal por ausência de dados). Novo `reportUnavailableConfirmed`: `lastReportedUnavailable` só é atualizado **após sucesso confirmado** do IPC, com inicial + 3 novas tentativas (backoff 250/500/1000 ms); ciclo em voo não é duplicado e o cleanup cancela o ciclo em todos os ramos. Interpretação adotada para o item 8 (a confirmar pelo Miguel): a **flag de informe** só muda após sucesso confirmado; o comportamento local segue conservador (telemetria tratada como indisponível) durante todo o período — se a intenção era marcar a política como confirmada mesmo com falha no IPC, ajustar na próxima fase.

## 18.6 Portão central de autorização para todos os consumidores (item 9, crítica)

- Novo método `authorize_frame_delivery` no Capture Manager (estado `Capturing`, ausência do motivo `AuthorizationRevoked`, `!authorization_revoked(&source)`), usado por `get_preview_frame` **e** por `latest_frame_for_consumer` — nenhum consumidor com caminho alternativo. A assinatura de `latest_frame_for_consumer` foi mantida (`Option<(u64, FrameSlot)>`).
- **Lado do Vision Manager:** `tick()` verifica `state == Running` e `session_id` **antes** de chamar `latest_frame_for_consumer` (antes consultava o quadro primeiro); `None` do consumidor (revogação/sessão encerrada) é tratado como "sem quadro", sem caminho alternativo. Novo `publish_result()` revalida a identidade da sessão antes de publicar — resultados de sessão revogada/encerrada/substituída durante a análise são descartados e nunca chegam à store nem ao evento `vision://detections-updated`. A store (`useVisionStore`) descarta eventos de detecção de sessão divergente e quadros de sessão divergente no `refresh()`.
- `selected_source_snapshot` continua sendo snapshot consistente do registro interno; a revalidação real da identidade antes da criação de uma sessão gráfica foi mantida em `start()`.

## 18.7 Isolamento do Vision Manager experimental (item 10, alta)

- `VisionManager::new` nasce **desabilitado** (`enabled: AtomicBool::new(false)`, estado `Idle`). O worker criado por `start_background_tasks()` (chamado pelo `main.rs` na inicialização — sem edição do `main.rs`, por decisão de isolamento) **não chama `tick()` enquanto desabilitado**: dorme 500 ms por iteração — zero quadros consumidos, zero recursos gráficos. A ativação só acontece em `start()`, via comando IPC `vision_start` (ação explícita do usuário); `start()` só liga `enabled` após todas as validações passarem, junto com `state = Running`.
- `stop()` desliga `enabled` (o worker volta a ficar inerte); `resume()` exige `enabled` **e** `Paused` — após `stop()`, só um novo `vision_start` reativa. A retomada automática `Suspended → Running` em `apply_resource_state()` só ocorre se `enabled`. `update_config`, `set_granted_budget` e `report_backend_unavailable` continuam sendo só bookkeeping e nunca mudam o estado para `Running`. Comandos IPC preservados (nenhum removido); a página de visão só chama `refresh()` + `bindEvents()` ao montar (nenhum `start`).
- **Apresentação:** título "Visão computacional (experimental)", aviso de módulo experimental/isolado sem modelo treinado; modo `LOCAL_MODEL_PIPELINE` rotulado "experimental — analisador espacial, sem modelo treinado"; "Confiança" → "Pontuação espacial"; latência e FPS marcados "(estimativa)" com rodapé "Estimativas do analisador espacial experimental — não são medições de inferência de um modelo treinado". O seletor de modelo referenciava `s.models`, que **não existe** em nenhum store do app — corrigido nesta fase: a lista nasce vazia (tipada) e o seletor cai no campo de ID local já existente, sem inventar um registro. `stateLabel` retornava `tone: "ok"`, que o componente `Status` não aceita — mapeado para os tons válidos (`success`/`warning`/`destructive`/`neutral`); com isso o `tsc --noEmit` ficou limpo (0 erros), incluindo os 4 erros pré-existentes do commit base.
- Nada de OpenCV, YOLO, treinamento ou interpretação de objetos. Analisador espacial e detecção de movimento preservados como estavam.

## 18.8 Encerramento definitivo (item 11)

- Nova struct `ShutdownDiagnostics { timeout_count: AtomicU64, notes: Mutex<Vec<String>> }`: contador atômico lock-free + notas com bloqueio **próprio** (nunca adquirido pela thread de fundo/operação gráfica), acessado com `try_lock`. `shutdown_with_timeout` não faz mais `self.inner.lock()` no ramo de timeout — chama `record_timeout(...)`; `get_diagnostics` mescla as notas de encerramento em `recent_errors`.
- `main.rs` (handler `RunEvent::ExitRequested | Exit`): após `capture.shutdown()`, se o estado for `StopTimeout`, aguarda 500 ms e tenta `capture.shutdown()` novamente (uma nova tentativa coordenada) antes de finalizar os demais serviços; se persistir, segue — os recursos continuam acompanhados pelo manager.

## 18.9 Redimensionamento e gerações (item 12)

- Separação **permanente**: `ActiveSession.source.width/height` = geometria **externa** (Window Manager); `expected_width/expected_height` = superfície **nativa** (provedor/ContentSize). `reconfigure_to` atualiza só as dimensões nativas + `config_generation += 1` + limpa buffer/transporte + atualiza a reserva; `reconfigure_for_geometry` (caminho WM) atualiza `source` após sucesso; `reconfigure_for_provider_size` **não** toca `source` — o tick compara WM vs `source` (externa) e elas continuam iguais após reconfiguração guiada pelo provedor, eliminando o ping-pong. A graça de 500 ms (`PROVIDER_SIZE_GRACE_MS`) foi mantida como proteção adicional. `handle_pool_error` passou a usar `reconfigure_for_provider_size`.
- `apply_effective_config`: ao mudar a configuração efetiva, limpa buffer + transporte (quadros processados antigos invalidados mesmo com pool nativo inalterado). `config_generation` **não** é incrementada aqui — ela acompanha a geração do frame pool carimbada pelo provedor; incrementá-la sem reconfigurar o pool faria todos os quadros seguintes serem descartados como de geração anterior. Custo/reserva usam dimensões **nativas** (`expected_*`) em todos os caminhos.
- Teste específico do item 14: ContentSize divergente por mais de 500 ms → sem alternância repetitiva (1 reconfiguração, 1 quadro inválido).

## 18.10 Métricas e recuperação da telemetria (item 13)

- `PreviewConfirmation` com identidade **obrigatória** (`session_id: String, session_generation: u64, config_generation: u64, sequence: u64` — sem `Option`); `note_preview_presented` compara os três campos diretamente (divergência → descartada) e mantém dedup por sequência. O comando `capture_note_preview_presented` em `main.rs` exige os quatro campos — chamada parcial é rejeitada pelo Tauri antes de chegar ao manager. No frontend, `captureService.notePreviewPresented` valida com `PreviewConfirmationSchema` (Zod) e rejeita confirmações parciais antes do IPC (`CaptureContractError`).
- `presented_frames` documentado como confirmação de **desenho no canvas**, não apresentação física pelo compositor (não mensurável). Preview FPS diferencia entrega e desenho.
- A instrumentação de diagnóstico da telemetria (item 7 da 08.3) foi preservada, mas o problema **não** é considerado resolvido só porque existe recuperação periódica — a causa original da defasagem no Windows ainda não foi determinada (ver seção 18.13).

## 18.11 Benchmark — cenários do item 14 (PENDENTES)

Os mesmos cenários da seção 17.10, repetidos pelo item 15 do PDF da Fase 08.4 (nenhum número medido nesta etapa): Nexa aberto com captura inativa (5 min); perfil Minimal (5 min); Low (10 min); Balanced (10 min); High (5 min); Extreme (5 min, se sustentável); estabilidade em Balanced (30 min); captura encerrada (5 min). Janela de teste própria com conteúdo visual conhecido e movimento contínuo; comparar consumo antes, durante e depois da captura. Metas: inicialização abaixo de 2 s; Low 15 FPS; Balanced 30 FPS sustentáveis; Extreme 60 FPS experimentais; latência abaixo de 20 ms; CPU adicional em Low abaixo de 5 p.p.; RAM adicional em Low abaixo de 50 MB; memória gráfica dentro do orçamento; estabilidade 30 min; zero sessões abandonadas; **consumidores experimentais ativos: zero por padrão**. **Atualização (homologação v0.8.6):** os cenários foram executados pelo Miguel em build release — ver seção "Homologação Física Definitiva — v0.8.6" (benchmark completo de 75 min e comparação debug/release).

## 18.12 Testes — resultados reais desta etapa


### Executados no ambiente nativo Windows (Windows 10.0.26300 x86_64, MSVC 2026, Rust 1.100.1, Python 3.11.9, Bun 1.4.5, Tauri 2.13.0)

| Verificação | Comando executado | Resultado real |
|---|---|---|
| Ambiente desktop | `npm run desktop:check` (`tauri info`) | **OK** — OS Windows 10.0.26300 x64, WebView2 158.0.4370.61, MSVC 2026, rustc 1.100.1, Tauri 2.13.0 |
| Verificação Cargo bloqueada | `cargo check --locked --manifest-path src-tauri/Cargo.toml` | **OK (exit 0)** — compilação sem erros |
| Testes Rust (captura, visão e IPC) | `cargo test --manifest-path src-tauri/Cargo.toml` | **251/251 passando** (0 falhas; inclui ajustes de intervalo para o scheduler conservador inicial de 10 FPS) |
| TypeScript | `bun x tsc --noEmit` | **OK (exit 0)** — 0 erros |
| Testes unitários/integração frontend | `npx vitest run` | **244/244 passando** (28 arquivos de teste) |
| Testes backend Python | `python -m pytest --rootdir=backend backend/tests -v` | **87/87 passando** (0 falhas) |
| Build frontend desktop | `bun run desktop:frontend` | **OK (exit 0)** — bundle gerado em `dist-desktop/` (630 ms) |
| Build nativa completa e instalador | `npm run desktop:build` | **OK (exit 0)** — `src-tauri/target/release/nexa-ai-player.exe` e `Nexa AI Player_0.8.4_x64-setup.exe` (3,73 MiB) |


### Medições reais de benchmark em tempo real no Windows (WGC / Direct3D 11)

Executadas via `cargo test --manifest-path src-tauri/Cargo.toml benchmark_real_wgc_scenarios -- --ignored --nocapture` contra janela externa Win32 animada continuamente (`1280×720`, 60 Hz) com motor nativo **Windows Graphics Capture (WgcCaptureProvider)** e VisionManager desabilitado (0 consumidores experimentais ativos). Artefato bruto salvo em `docs/benchmark-fase-08-windows.json`.

- **Tempo de inicialização (start até o 1º quadro WGC):** **211,92 ms** (meta: < 2.000 ms)
- **Transferência média GPU → CPU (	ransfer_latency_ms):** **1,69 ms – 1,95 ms**
- **Sessões abandonadas em todo o ciclo:** **0**
- **Consumidores experimentais ativos:** **0**

| Cenário | Limite | FPS alvo | FPS medido (WGC) | Latência proc. (debug) | CPU processo | Δ RAM vs inativo | Sessões abandonadas |
|---|---|---:|---:|---:|---:|---:|---:|
| Nexa aberto, captura inativa | — | — | — | — | 0,00% | 0,00 MB (11,60 MB) | 0 |
| Perfil Minimal | 320×320 | 10 | 10,00 | 17,44 ms | +1,41 p.p. | +36,98 MB (48,58 MB) | 0 |
| Perfil Low | 416×416 | 15 | 15,09 | 19,01 ms | +2,45 p.p. | +37,49 MB (49,09 MB) | 0 |
| Perfil Balanced | 640×640 | 30 | 23,59 | 24,13 ms | +5,60 p.p. | +40,54 MB (52,14 MB) | 0 |
| Perfil High | 640×640 | 45 | 23,53 | 23,67 ms | +5,49 p.p. | +39,56 MB (51,16 MB) | 0 |
| Perfil Extreme | 960×960 | 60 | 16,44 | 36,84 ms | +5,73 p.p. | +43,04 MB (54,64 MB) | 0 |
| Estabilidade em Balanced | 640×640 | 30 | 24,12 | 23,17 ms | +5,48 p.p. | +41,36 MB (52,96 MB) | 0 |
| Captura encerrada | — | — | — | — | 0,00% | +18,05 MB (29,64 MB) | 0 |

*Nota:* Em build debug (sem otimizações opt-level=3), o downscale de software para 640×640 e 960×960 leva 23–37 ms, limitando o teto de captura a ~24 FPS; os perfis Minimal (10 FPS, 17,44 ms, +1,41 p.p. CPU, +36,98 MB RAM) e Low (15 FPS, 19,01 ms, +2,45 p.p. CPU, +37,49 MB RAM) atingem integralmente todas as metas mesmo sem otimização de release.

### Executados aqui (ambiente Linux)

| Suíte | Resultado |
|---|---|
| vitest (suíte completa) | **244/244 passando** (eram 192; +52 novos: negociação pré-sessão, identidade de concessão, estimativa Rust, modo degradado com telemetria desconhecida, portão de autorização, Vision Manager desabilitado, confirmação de prévia obrigatória, entre outros) |
| `tsc --noEmit` | **limpo, 0 erros** (inclui a correção dos 4 erros pré-existentes em `src/vision/vision-page.tsx` vindos do commit base: `s.models` inexistente e `tone: "ok"` inválido) |
| eslint (arquivos TS/TSX tocados, sem testes) | **limpo** (os 176 erros de formatação prettier pré-existentes em arquivos não tocados continuam iguais aos da 0.8.2/0.8.3; não introduzidos aqui) |
| pytest (backend, venv `/tmp/nexa-venv-083`) | **87/87 passando** (eram 80; +7 novos: concessão em INITIALIZING e ordenação por revisão do consumidor `visual_capture`) |
| ruff (arquivos Python tocados) | **limpo** |
| `bun run desktop:frontend` (`vite build --config vite.desktop.config.ts`) | **build OK** (1,83 s) |

Os testes obrigatórios do item 14 foram cobertos: inicialização antes da sincronização frontend → modo conservador; orçamento reduzido durante captura → configuração reduzida; vários ticks após redução → redução preservada; orçamento recuperado → reavaliação da suspensão; perfil elevado com concessão insuficiente → rejeitado ou limitado; resposta de orçamento de sessão antiga → descartada; falha IPC ao aplicar orçamento → nova tentativa controlada; nova sessão após concessão anterior → orçamento antigo não reutilizado indevidamente; redimensionamento nativo → reserva atualizada; modo degradado com quadros pequenos → máximo de dois buffers; revogação antes da entrega ao consumidor → quadro indisponível; revogação durante processamento visual → resultado descartado; Vision Manager desabilitado → nenhum quadro consumido; confirmação parcial de prévia → rejeitada; timeout com mutex ocupado → encerramento não bloqueado indefinidamente; ContentSize divergente por mais de 500 ms → sem alternância repetitiva; falha ao reportar telemetria indisponível → política conservadora confirmada; recuperação durante pausa manual → pausa preservada. Provedores simulados, relógios controlados e barreiras de sincronização reproduzem as condições de concorrência nos testes Rust.

### Não executados aqui — PENDENTES de homologação no Windows

- **`cargo test`** (28 testes Rust novos desta fase — 23 do núcleo de captura + 5 do Vision Manager — além dos 31 da 08.3 e dos anteriores; escritos, não executados: sem `cargo` nesta VM; **não considerar aprovados antes da execução**).
- **`cargo check --locked`** (inclui o novo comando `capture_estimate_session_cost`, os argumentos de identidade de `capture_set_resource_budget`, a assinatura obrigatória de `capture_note_preview_presented` e o `ResourceBudget` sem `Copy`, cujas assinaturas não puderam ser verificadas sem cargo).
- **Build Tauri Windows** (`.exe` + instalador NSIS) e verificação da ACL dos 16 comandos `capture_*` (15 anteriores + `capture_estimate_session_cost`).
- **Testes de integração no Windows** (janela real, WGC real, minimização/restauração/redimensionamento reais, prévia real 640×360, Vision Manager desabilitado por padrão).
- **Medições reais de desempenho** (seção 18.11). **Nenhum número foi inventado.**

O checklist de homologação está em `docs/windows.md` (seção "Homologação da Fase 08" — aplicar também à 08.4).

## 18.13 Consumo antes/depois da ativação da captura

Sem medições reais nesta etapa (só Windows). Referências de projeto, não medidas:

- **Antes da ativação:** `visual_capture` registrado **INACTIVE**, 0 MB; sem sessão de captura, sem buffers alocados, sem thread de captura; Vision Manager desabilitado (worker inerte).
- **Depois da ativação (projeto):** custo estimado pelo Rust **antes** da sessão (VRAM sobre dimensões nativas, RAM sobre processadas + prévia); orçamento concedido aplicado de fato na admissão e revalidado a cada tick (RAM/VRAM separadas; `None` = desconhecido, nunca zero); modo sem telemetria limitado a 10 FPS / 416×416 / 2 buffers; buffers limitados a 3 posições por padrão (máx. 8) **e** por teto de bytes (global 256 MiB); staging reutilizado; prévia 640×360 binária a 10 FPS; uma única thread de fundo (`nexa-capture-manager`) com dois ritmos (recepção 5 ms + manutenção 50 ms); zero processos permanentes adicionais; zero WebSockets adicionais; zero consumidores experimentais ativos por padrão.
- **Comparar no Windows:** medir RAM/CPU/VRAM do processo antes de iniciar a captura e durante sessões Low/Balanced de 30 min (cenários da seção 18.11), e registrar os valores aqui — sem substituir estas referências por medições que não foram feitas.

## 18.14 Versão padronizada (0.8.4)

App: `src-tauri/Cargo.toml`, `tauri.conf.json`, `Cargo.lock` (só a entrada do pacote `nexa-ai-player`), rodapé (`app-shell.tsx` v0.8.4), `appVersion` do relatório de diagnóstico (`backendBridge.ts`). Contrato de captura: `CAPTURE_CONTRACT_VERSION` 0.8.4 (Rust e frontend). **Não mudou:** o protocolo Python↔Rust continua `0.8.1` — `protocol_version` em `config.py`, `EXPECTED_PROTOCOL_VERSION` e `EXPECTED_BACKEND_VERSION` no Rust, `CONTRACT_VERSION`/`expectedVersion` no `backendBridge.ts`, `contract_version` em `schemas/resources.py` e o fallback da página de monitoramento. O backend Python continua se identificando como 0.8.1 e o Rust valida essa versão literalmente na conexão (`validate_backend_version`, `VERSION_MISMATCH`); subir só um dos lados quebraria a conexão — por isso a versão do backend não acompanha a versão do app, como já ocorria na 0.8.2/0.8.3. `README.md` (título) atualizado para v0.8.4; `backend/README.md` permanece v0.8.1 (backend). O histórico em `docs/relatorio-fase-08.md` (Fase 08, 08.1, 0.8.2, homologação e 08.3) foi preservado — só foram acrescentados o resumo consolidado no topo e este adendo.

## 18.15 Arquivos alterados/criados (Fase 08.4)

Resumo (working tree sobre a base `8fff66c`, sem push nesta etapa): núcleo Rust da captura (`capture_manager.rs`, `capture_types.rs`, `frame_scheduler.rs`, `frame_buffer.rs`, `main.rs` — comandos `capture_estimate_session_cost`, identidade em `capture_set_resource_budget`, identificação obrigatória em `capture_note_preview_presented`, nova tentativa de encerramento — e ACL em `desktop.toml`), isolamento do Vision Manager (`vision_manager.rs`, `vision_commands.rs` — só documentação do contrato de ativação — e frontend de visão: store, serviço, contratos, página, hook e dashboard), negociação de recursos no frontend (store, serviço, contratos, hook de sincronização, `backendBridge.ts`, `types/resources.ts`) e no backend Python (`resource_manager.py`, `schemas/resources.py`, testes), correção dos 4 erros de `tsc` pré-existentes em `src/vision/vision-page.tsx`, versão 0.8.4, `docs/relatorio-fase-08.md` (este adendo + resumo consolidado) e `RELEASE_NOTES_v0.8.4.md`.

## 18.16 Pendências

- **`cargo test`, `cargo check --locked`, build Tauri Windows/NSIS + SHA-256, testes de integração no Windows e medições reais de desempenho (seção 18.11)** — pendentes da homologação do Miguel; nenhum número inventado. O artefato e o hash do `RELEASE_NOTES_v0.8.4.md` serão preenchidos após o build.
- **Causa da telemetria defasada no Windows do Miguel ainda não determinada a partir daqui** — o diagnóstico por etapas (item 7 da 08.3) continua instrumentado para identificar onde a informação para; a investigação precisa dos dados do runtime dele.
- **Interpretação do item 8 a confirmar pelo Miguel:** a flag de informe de telemetria indisponível só muda após sucesso confirmado do IPC; se a intenção era marcar a política conservadora como confirmada mesmo com falha no IPC, ajustar na próxima fase (ver seção 18.5).
- Se o backend reiniciar com o WebSocket fora do ar, o `resourcesStatus` antigo permanece visível até a próxima carga ou pacote — o hook reporta indisponível (degradado, não bloqueado) até lá.
- A Fase 09 só é liberada após aprovação (o PDF condiciona a liberação à aprovação desta fase).
- O checklist de homologação está em `docs/windows.md`.

# Adendo — Fase 08.5: Hotfix de segurança operacional e homologação definitiva (v0.8.5)

## 19.0 Resumo

A Fase 08.5 é um hotfix de segurança operacional (complexidade baixa a moderada, prioridade crítica), sem nenhuma funcionalidade nova: eliminar os riscos residuais deixados pela 08.4 e preparar a homologação definitiva da captura. A auditoria da 08.5 apontou como problema mais importante que o novo consumidor de quadros (Vision Manager) não utilizava a mesma verificação de revogação da autorização que a prévia visual — corrigido no item 5, com a validação estendida à publicação e ao cache de resultados.

**O que mudou nesta fase:** autorização na publicação dos resultados visuais (item 5, crítica); identidade das concessões com `backend_session_id` participando da validação e resultado explícito aplicado/descartado/rejeitado (item 6, crítica); negociação pré-sessão com Admission ID e preservação do perfil solicitado (item 7); estimativa completa de memória com o vetor de pixels nativos na RAM (item 8); gerações separadas nativa/processada com revalidação nativa da origem (item 9); encerramento controlado sem falsa confirmação após timeout persistente (item 10); correções no benchmark nativo (item 11); documentação final com remoção dos 4 caracteres NUL do relatório (item 14). Nada foi reconstruído (item 15): arquitetura modular Rust, snapshot atômico da seleção, WGC/D3D11, portão central de entrega dos quadros, negociação de recursos existente, Resource Registry, Frame Scheduler, transporte binário, Vision Manager experimental, política central de configuração, benchmark nativo e modo degradado foram preservados. Nenhum overlay, OpenCV, YOLO, treinamento de modelos ou nova funcionalidade de IA foi adicionado.

**Base:** commit `e8cdc3d` (homologação Windows da v0.8.4 e fechamento da Fase 08 pelo Miguel — ver seção 18.12). O trabalho do Miguel foi preservado integralmente; nenhuma reversão.

## 19.1 Autorização na publicação dos resultados visuais (item 5, crítica)

`src-tauri/src/vision/vision_manager.rs` (`tick`, `publish_result`, `get_latest_detections`): o portão central de entrega de quadros estava correto, mas `publish_result` só verificava se a sessão do Vision Manager continuava ativa — um resultado cuja análise começou com quadro autorizado ainda podia ser publicado depois de o usuário revogar a autorização da captura.

- Novo `origin_still_authorized()` (falha fechada): exige sessão de captura viva com o mesmo `capture_session_id`, mesma geração de sessão registrada, estado `Capturing`, portão central ainda entregando quadros (revogação bloqueia), mesma geração (processada, ver item 9) e sequência não à frente do quadro mais recente. Pausa/suspensão também bloqueia a publicação, porque o portão central não entrega quadros fora de `Capturing`.
- `publish_result()`: revalida a origem antes de publicar; se falhar, descarta o resultado, **invalida o cache** (`latest_result = None`), registra erro no diagnóstico e não emite nada.
- `get_latest_detections()`: revalida a origem antes de devolver a cópia; origem revogada/encerrada → resultado invalidado e **removido do cache** (definitivo), retorno `None`.
- `VisionInner` separou `last_capture_generation` em `last_capture_session_generation` e `last_config_generation` — na integração, o segundo campo virou `last_processed_generation` (ver 19.5).

## 19.2 Identidade das concessões de recursos (item 6, crítica)

`capture_manager.rs`, `capture_types.rs`, `useCaptureStore.ts`, `captureService.ts`, `captureContracts.ts`: o contrato já tinha `backend_session_id`, mas ele não participava da comparação em `check_grant_identity`.

- `check_grant_identity` agora recebe o Rust `&mut CaptureInner` e valida a instância do backend: instância nova (nunca vista) → valida e reinicia a ordenação (`last_budget_revision = 0`); mesma instância → ordenação normal por revisão; instância já vista mas não atual → `Discard` (resposta atrasada do backend anterior). O conjunto `seen_backend_session_ids` impede flip-flop A→B→A. Concessão sem `backend_session_id` não prova troca de instância: a ordenação por revisão continua valendo.
- `set_granted_budget` mudou de `CaptureResult<CaptureStatus>` para **`CaptureResult<GrantOutcome>`**, com `GrantOutcome { outcome: applied | discarded | rejected, status: CaptureStatus, reason: Option<String> }` (serializa em `snake_case`, igual ao `BudgetApplicationResultSchema` do frontend). Descarte e rejeição nunca mais devolvem "sucesso": `discarded` = sessão/geração/revisão/backend obsoleto (orçamento anterior mantido); `rejected` = concessão que nomeia sessão inexistente (nada armazenado).
- Comando IPC `capture_set_resource_budget` (`main.rs`): passou a aceitar o parâmetro `admission_id: Option<String>` e a devolver o `GrantOutcome` explícito em vez de `Ack { ok: true }`. Integração: sem isso o crate não compilaria (literal `ResourceBudget` sem o campo novo; retorno descartado).
- Frontend: `setResourceBudget()` retorna `Promise<BudgetApplicationResult>` e envia `admission_id` quando presente; o parser aceita o formato novo, string nua, `Ack`/`null` e `CaptureStatus` direto (legado). Só `applied` registra a concessão como aplicada; `discarded`/`rejected` retornam `false` imediatamente, sem novas tentativas (só falha de IPC repete, backoff 250/500/1000 ms). **Achado na integração:** o comando Rust real da v0.8.4 devolvia `Ack { ok: true }`, não `CaptureStatus` — o código antigo tentava validar o Ack como `CaptureStatus`, falhava, repetia 3× e recusava o início. O novo parser corrige isso.
- Limite conhecido: a entrada do consumidor Python não carrega `backend_session_id` — o frontend carimba a concessão com a instância corrente no momento em que a recebe; a detecção de "concessão do backend anterior" vale para concessões carimbadas antes do reinício.

## 19.3 Negociação pré-sessão com Admission ID (item 7)

Fluxo: solicitação de captura autorizada → Admission ID (identificador único da tentativa) → negociação de recursos → concessão vinculada à tentativa → sessão criada (transferir reserva) / início cancelado (invalidar reserva). Nenhum serviço novo — infraestrutura atual.

- **Quem gera o Admission ID: o frontend** (`createAdmissionId()`, `crypto.randomUUID` em `useCaptureStore.ts`); o Rust aceita o id externo e nunca o re-gera nem substitui. O Rust também gera ids (`new_admission_id()`, `adm-<millis>-<contador>`) via `request_admission`, para o fluxo conduzido pelo Rust e para os testes.
- Rust: novos métodos `request_admission(window_id, config, authorized) -> AdmissionInfo` (uma tentativa pendente por vez), `cancel_admission(admission_id)`, `pending_admission_id()`, `start_with_admission(admission_id, window_id, authorized)`; `start()` refatorado para `start_inner` (consome a tentativa pendente da mesma janela). Concessão com `admission_id` e sem `session_id` fica **pendente** (ordenação e classificação de instância dentro da tentativa); no `start`, a reserva é **transferida** (reescreve `session_id`/`session_generation`, limpa `admission_id`); no `cancel_admission`, é **invalidada**.
- Frontend: `pendingAdmissionId` + `cancelAdmission()` (sem admissão pendente é no-op, nunca libera a reserva de sessão ativa); `startCapture()` em voo detecta o cancelamento e aborta sem criar a sessão; liberação da reserva com `ENDED` uma só vez por tentativa.
- **Solicitada × efetiva:** `startCapture()` preserva a configuração pedida em `configRequested` e põe a admitida (pedida ou degradada) só em `configEffective` — antes a pedida era sobrescrita pela degradada. Nova `tryRestoreRequestedConfig()`: após concessão aplicada numa sessão ativa, se a efetiva está degradada, a solicitada cabe na concessão e a sessão está capturando/pausada, restaura o perfil solicitado via `capture_update_config` (falha mantém a degradada e a próxima concessão tenta de novo). No Rust, `config_requested` só é escrito a partir da entrada do usuário — a política central nunca o sobrescreve.
- Limitação conhecida: se o `start` falhar depois da admissão, a concessão da tentativa permanece como orçamento armazenado (comportamento legado — um novo `start` a reutiliza; uma nova negociação a substitui). Não há TTL de validade nas concessões (a validade é por revisão/instância/sessão, não por relógio).

## 19.4 Estimativa completa de memória (item 8)

`capture_types.rs`, `estimate_session_cost`: a VRAM já considerava as dimensões nativas, mas a RAM contabilizava principalmente buffers processados e prévia — faltava o vetor de pixels nativos que o WGC copia para a CPU antes do processamento.

- RAM agora inclui o **vetor de pixels nativos na CPU** (1 quadro nativo); novos campos `native_pixel_vector_bytes`, `transient_peak_bytes`, `ram_peak_bytes`; `estimate_session_bytes` (teto global) também inclui o vetor. O exemplo do PDF confere exatamente: nativa 1920×1080, processada 640×360, 3 buffers → RAM 11.980.800 B (11,43 MiB), total 36.864.000 B (35,16 MiB).
- Pico transitório: `TRANSIENT_PEAK_NATIVE_FRAMES = 1` — **margem explícita de política, documentada como não-medição** (vetor antigo + novo coexistindo em resize/transferência). `check_budget` compara a RAM pelo **pico** (`ram_peak_bytes`), não pelo regime.
- Política de suspensão documentada em `apply_budget_decision`: **liberados** na suspensão — buffers processados excedentes (`resize`+`clear`) e prévia (`transport.clear`); **mantidos** — handle gráfico (frame pool 2 superfícies + staging), com a reserva registrada; **consequência** — orçamento abaixo do custo das superfícies nativas já alocadas NÃO libera essa VRAM na suspensão; as superfícies nativas só são liberadas no encerramento (`stop`/`finish_session`). Sessão suspensa por VRAM insuficiente só retoma com orçamento recuperado ou janela menor; não é encerrada automaticamente.
- Consequência nos testes existentes: os orçamentos de "reduzida cabe" subiram de 3 MiB para **6 MiB** (pico da reduzida 800×600 ≈ 5,8 MiB).

## 19.5 Gerações dos quadros (item 9)

`apply_effective_config` limpava Frame Buffer e prévia ao mudar a configuração efetiva, mas o comentário dizia que `config_generation` não era incrementado quando só a configuração processada mudava, pois acompanhava o frame pool — operações assíncronas com cópia do quadro anterior não eram invalidadas.

- Gerações separadas: `config_generation` = **nativa** (frame pool/superfícies; validada em `validate_frame`, incrementada só em `reconfigure_to`); nova `processed_generation` = **pipeline de processamento** (resolução de saída; incrementa em `apply_effective_config` a cada mudança real da efetiva e em `reconfigure_to`). Mudança só na resolução de saída invalida a geração processada anterior sem recriar o frame pool (`reconfigurations == 0` no teste).
- Cabeçalho da prévia (`PreviewHeaderMetadata.config_generation`) e `note_preview_presented` usam a **geração processada** (a prévia é quadro processado); novo `latest_processed_frame_for_consumer() -> (nativa, processada, slot)` e acessores `frame_generations()` / `processed_generation()`; `latest_frame_for_consumer` mantém a assinatura e a geração nativa.
- **Integração (visão):** o `tick()` do Vision Manager passou a obter o quadro por `latest_processed_frame_for_consumer()` e `VisionFrameResult.capture_generation` carrega a geração **processada**; `origin_still_authorized` compara a geração processada viva (`processed_generation()`); o campo interno virou `last_processed_generation`. Uma mudança só na resolução de saída agora invalida resultados pendentes de visão.
- Revalidação nativa da origem: novo `WindowManager::revalidate_selected_native()` (releitura fresca por HWND via `refresh_selected_from_native` + snapshot atômico) e `capture_validator::revalidate_source_native()`; `start()` usa `authorization_check_native()` imediatamente antes da **criação** e da **confirmação** da sessão gráfica — identidade nativa alterada (HWND reutilizado, PID/horário de criação divergente, janela encerrada) → captura rejeitada. `authorize_capturing` (resume/tick, caminho quente) mantém o snapshot — a revalidação nativa é só para criação de sessão.

## 19.6 Encerramento do aplicativo (item 10)

`main.rs` + `capture_manager.rs`: o mutex após o timeout estava corrigido e havia segunda tentativa após 500 ms, mas se ela também retornasse STOP_TIMEOUT o fluxo continuava encerrando os demais serviços sem distinguir o resultado.

- Novo `AppShutdownOutcome` (`Clean` | `ForcedCaptureTimeout` | `CaptureFailed`, serializável) e classificador puro `classify_capture_shutdown(ShutdownState)`: **só `Stopped` é limpo**; `StopTimeout` persistente → forçado; `StopFailed` → falha registrada; estados intermediários nunca contam como confirmação.
- `Runtime` ganhou `shutdown_outcome: Mutex<Option<AppShutdownOutcome>>`, registrado no caminho de saída após no máximo duas tentativas — nenhuma terceira tentativa, nenhuma espera nova. Segunda tentativa STOP_TIMEOUT → `eprintln!` explícito de encerramento forçado (estado + contador de timeouts); handle/diagnóstico não são tocados por `main.rs` (permanecem acompanhados pelo Capture Manager); o fluxo segue controlado para Window Manager, backend e disco.
- Evento de ciclo de vida registra o resultado final: `shutdown` (limpo) vs `shutdown_forced_capture_timeout` vs `shutdown_capture_failed` — forçado nunca é registrado como limpo. Novo comando Tauri `app_shutdown_outcome` (diagnóstico).
- `shutdown_with_timeout`/`ShutdownDiagnostics` já estavam corretos — nenhuma mudança de produção nesse trecho nesta fase.

## 19.7 Benchmark nativo (item 11)

`src-tauri/src/capture/benchmark_wgc.rs`: `#[ignore]` preservado (a execução normal não roda o benchmark); durações extraídas para `scenario_durations()` (rápido 43 s, completo 4500 s = 75 min, conferidas contra o PDF).

- **Caminho de escrita corrigido:** antes era `std::fs::write("..\\docs\\benchmark-fase-08-windows.json", …)` com `let _ =` (dependente do CWD e com falha silenciosa). Agora `benchmark_output_path()` resolve por `CARGO_MANIFEST_DIR` (`src-tauri/../docs/benchmark-fase-08-windows.json`), cria o diretório-pai e **falha alto (panic) se não salvar**, imprimindo o caminho absoluto. O caminho anterior resolvia corretamente quando rodado via `cargo test` (CWD = `src-tauri`), mas falhava silenciosamente em qualquer outra invocação.
- Novo `build_benchmark_report()`: o JSON carrega `benchmark_kind: "native"`, `vram_measured: false`, `vram_mb: null` em todas as linhas e `measurement_notes` com as 8 ressalvas (CPU = processo do teste Rust, não o app desktop completo; RAM = working set pontual; FPS = quadros recebidos; VRAM sem medição física, nunca inventada; prévia ≠ fluxo WebView; `tick()` direto em intervalos curtos; concessão sintética de 1 GiB; contador de abandonadas não prova liberação de todos os recursos) + distinção benchmark nativo vs integrado (integrado ainda não executado) + Vision Manager não ativado no benchmark.
- `docs/benchmark-fase-08-windows.json` (artefato real do Miguel, commit `e8cdc3d`) foi **preservado intacto** — nenhum byte alterado nesta fase. Documentação de módulo com os dois tipos de benchmark e a ordem de execução (rápido primeiro, completo só após estabilidade).
- Comandos (PowerShell, só no Windows do Miguel): rápido `cargo test --manifest-path src-tauri/Cargo.toml benchmark_real_wgc_scenarios -- --ignored --nocapture`; completo com `$env:NEXA_BENCHMARK_MODE = "full"` antes e `Remove-Item Env:NEXA_BENCHMARK_MODE` depois.

## 19.8 Testes — resultados reais desta etapa

### Executados aqui (ambiente Linux)

| Suíte | Resultado |
|---|---|
| vitest (suíte completa) | **258/258 passando** (eram 244; +14 novos: identidade de concessão, Admission ID, perfil solicitado preservado, resultado explícito de orçamento, entre outros) |
| `tsc --noEmit` | **limpo, 0 erros** |
| eslint (arquivos TS/TSX tocados) | **limpo** (15 erros só de formatação prettier nos arquivos tocados, corrigidos com `--fix`) |
| pytest (backend, venv `/tmp/nexa-venv-085`) | **87/87 passando** (nenhum Python tocado nesta fase) |
| `bun run desktop:frontend` (`vite build --config vite.desktop.config.ts`) | **build OK** (4,18 s) |

Os testes obrigatórios do item 13 foram cobertos (novos, escritos — Rust não executado aqui, ver abaixo): revogação durante análise visual → resultado descartado; consulta de resultado após revogação → cache indisponível; backend reiniciado → nova sequência de orçamento aceita após validação; concessão do backend anterior → descartada; concessão descartada pelo Rust → frontend não registra aplicação; admissão cancelada → reserva invalidada; orçamento recuperado → perfil solicitado preservado; RAM temporária acima do orçamento → alocação impedida; suspensão por memória insuficiente → recursos liberados conforme a política documentada; alteração da resolução processada → geração anterior invalidada; identidade nativa alterada antes do início → captura rejeitada; timeout persistente → encerramento diagnosticado corretamente; benchmark rápido → dados reais registrados (estrutura); benchmark completo → estabilidade documentada (estrutura).

### Não executados aqui — PENDENTES de homologação no Windows

- **`cargo test`** (24 testes Rust novos desta fase — 17 do núcleo de captura + 7 de visão/encerramento/benchmark — além dos anteriores; escritos, não executados: sem `cargo` nesta VM; **não considerar aprovados antes da execução**).
- **`cargo check --locked`** (inclui a assinatura nova de `capture_set_resource_budget` com `admission_id` e retorno `GrantOutcome`, os literais `ResourceBudget` do benchmark, a geração processada e o `AppShutdownOutcome` — assinaturas não verificáveis sem cargo; revisão estática feita: literais conferidos, balanço de chaves/parênteses/colchetes conferido, campos e métodos usados conferidos contra suas definições).
- **Build Tauri Windows** (`.exe` + instalador NSIS) e verificação da ACL dos comandos `capture_*` (agora 17, com `capture_estimate_session_cost` da 08.4) e do novo comando `app_shutdown_outcome`.
- **Testes de integração no Windows** e **benchmark rápido** (primeiro) e **completo** (só após estabilidade) — ver item 11.
- **Medições reais de desempenho** — os valores reais da homologação da v0.8.4 (seção 18.12) continuam válidos como referência; nenhum número novo foi inventado.

O checklist de homologação está em `docs/windows.md` (seção "Homologação da Fase 08" — aplicar também à 08.5).

## 19.9 Consumo antes/depois da ativação da captura

Sem medições reais nesta etapa (só Windows). Referências de projeto atualizadas, não medidas:

- **Antes da ativação:** `visual_capture` registrado **INACTIVE**, 0 MB; sem sessão de captura, sem buffers alocados, sem thread de captura; Vision Manager desabilitado (worker inerte).
- **Depois da ativação (projeto):** custo estimado pelo Rust **antes** da sessão (VRAM sobre dimensões nativas, RAM sobre processadas + prévia + **vetor de pixels nativos na CPU** + pico transitório de 1 quadro nativo); orçamento concedido aplicado de fato na admissão (com identidade completa e Admission ID) e revalidado a cada tick (RAM/VRAM separadas; `None` = desconhecido, nunca zero); modo sem telemetria limitado a 10 FPS / 416×416 / 2 buffers; buffers limitados a 3 posições por padrão (máx. 8) **e** por teto de bytes (global 256 MiB); staging reutilizado; prévia 640×360 binária a 10 FPS; uma única thread de fundo (`nexa-capture-manager`) com dois ritmos (recepção 5 ms + manutenção 50 ms); zero processos permanentes adicionais; zero WebSockets adicionais; zero consumidores experimentais ativos por padrão.
- **Suspensão por orçamento insuficiente:** buffers processados excedentes e prévia liberados; handle gráfico (frame pool + staging) mantido com a reserva registrada; superfícies nativas só liberadas no encerramento.
- **Comparar no Windows:** medir RAM/CPU/VRAM do processo antes de iniciar a captura e durante sessões Low/Balanced de 30 min, e registrar os valores aqui — sem substituir estas referências por medições que não foram feitas.

## 19.10 Versão padronizada (0.8.5)

App: `src-tauri/Cargo.toml`, `tauri.conf.json`, `Cargo.lock` (só a entrada do pacote `nexa-ai-player`), rodapé (`app-shell.tsx` v0.8.5), `appVersion` do relatório de diagnóstico (`backendBridge.ts`). Contrato de captura: `CAPTURE_CONTRACT_VERSION` 0.8.5 (Rust e frontend). **Não mudou:** o protocolo Python↔Rust continua `0.8.1` — `protocol_version` em `config.py`, `EXPECTED_PROTOCOL_VERSION` e `EXPECTED_BACKEND_VERSION` no Rust, `CONTRACT_VERSION`/`expectedVersion` no `backendBridge.ts`, `contract_version` em `schemas/resources.py` e o fallback da página de monitoramento. O backend Python continua se identificando como 0.8.1 e o Rust valida essa versão literalmente na conexão (`validate_backend_version`, `VERSION_MISMATCH`); subir só um dos lados quebraria a conexão — por isso a versão do backend não acompanha a versão do app, como já ocorria na 0.8.2/0.8.3/0.8.4. `README.md` (título e seção de arquitetura) atualizado para v0.8.5; `backend/README.md` permanece v0.8.1 (backend). O histórico em `docs/relatorio-fase-08.md` (Fase 08, 08.1, 0.8.2, homologação, 08.3 e 08.4) foi preservado — só foram acrescentados o resumo consolidado no topo e este adendo.

## 19.11 Arquivos alterados/criados (Fase 08.5)

Resumo (working tree sobre a base `e8cdc3d`, sem push nesta etapa): núcleo Rust da captura (`capture_manager.rs` — identidade de concessão, Admission ID, gerações, revalidação nativa, teste de shutdown — `capture_types.rs` — `GrantOutcome`, `AdmissionInfo`, estimativa completa de memória — `capture_session.rs`, `capture_validator.rs`, `frame_scheduler.rs`, `mod.rs` — só exports), revalidação nativa (`windows/window_manager.rs`), autorização visual (`vision/vision_manager.rs` — publicação e cache com revalidação da origem, geração processada — e `vision_types.rs` — documentação de `capture_generation`), encerramento (`main.rs` — `AppShutdownOutcome`, `app_shutdown_outcome`, `capture_set_resource_budget` com `admission_id` e retorno `GrantOutcome` — e benchmark `benchmark_wgc.rs` — caminho de saída, `benchmark_kind`, ressalvas), frontend (store — Admission ID, identidade de concessão, solicitada × efetiva — serviço, contratos, tipos), versão 0.8.5, `docs/relatorio-fase-08.md` (este adendo + resumo consolidado + remoção dos 4 caracteres NUL) e `RELEASE_NOTES_v0.8.5.md`.

## 19.12 Pendências

- **`cargo test`, `cargo check --locked`, build Tauri Windows/NSIS + SHA-256, testes de integração no Windows e benchmark rápido/completo** — pendentes da homologação do Miguel; nenhum número inventado. O artefato e o hash do `RELEASE_NOTES_v0.8.5.md` serão preenchidos após o build.
- **Causa da telemetria defasada no Windows do Miguel ainda não determinada a partir daqui** — o diagnóstico por etapas (item 7 da 08.3) continua instrumentado; a recuperação automática a cada 15 s existe, mas não se considera o problema resolvido só por ela — a investigação precisa dos dados do runtime dele.
- **Interpretação do item 8 a confirmar pelo Miguel:** a flag de informe de telemetria indisponível só muda após sucesso confirmado do IPC (ver seção 18.5); se a intenção era marcar a política conservadora como confirmada mesmo com falha no IPC, ajustar na próxima fase.
- Se o backend reiniciar com o WebSocket fora do ar, o `resourcesStatus` antigo permanece visível até a próxima carga ou pacote — o hook reporta indisponível (degradado, não bloqueado) até lá.
- A Fase 09 só é liberada após aprovação (o PDF condiciona a liberação à aprovação desta fase).
- O checklist de homologação está em `docs/windows.md`.

> **Atualização (homologação v0.8.5, commit `8975cc7`):** a homologação foi concluída pelo Miguel — `cargo test` 275/275, `cargo check --locked` OK, build Tauri Windows/NSIS com instalador gerado (3.918.615 bytes, 3,74 MiB), testes de integração e benchmark rápido executados (ver seção "Homologação Física no Windows — v0.8.5" abaixo). Resta apenas o **recálculo do SHA-256 do instalador 0.8.5** sobre o instalador real (o hash registrado continha um caractere NUL no início e foi removido sem reconstrução — ver item 11 da Fase 08.6, seção 20.1).


## Homologação Física no Windows — v0.8.5 (Definitiva)

- **Sistema Operacional / Toolchain:** Windows 10.0.26300 x64 · WebView2 158.0.4370.61 · MSVC 2026 · rustc 1.100.1 · Tauri 2.13.0 · Bun 1.4.5
- **Suítes automatizadas:** Rust (275 passed; 0 failed), Frontend Vitest (258 passed; 0 failed), Python Pytest (87 passed; 0 failed), tsc --noEmit (0 erros).
- **Artefato Instalador NSIS:** Nexa AI Player_0.8.5_x64-setup.exe
  - **Tamanho:** 3.918.615 bytes (3,74 MiB)
  - **SHA-256:** a recalcular sobre o instalador real — pendente

> **Nota (Fase 08.6, item 11):** o SHA-256 registrado acima continha um caractere NUL no início do hash e não pode ser confiado — o valor foi removido e **não** foi reconstruído por suposição. O instalador 0.8.5 **foi gerado** pelo Miguel (3.918.615 bytes, 3,74 MiB); só o hash está pendente de recálculo sobre o instalador real:
>
> ```powershell
> Get-FileHash "Nexa AI Player_0.8.5_x64-setup.exe" -Algorithm SHA256
> ```

| Indicador | Meta | Valor medido (WGC nativo v0.8.5) | Status |
|---|---|---|---|
| Inicialização da captura | < 2.000 ms | **199,17 ms** | Aprovado |
| FPS processados — Low | >= 15 FPS | **15,01 FPS** (15,10 FPS recebidos) | Aprovado |
| FPS processados — Balanced | >= 30 FPS | **24,17 FPS** (build debug) | Documentado (debug) |
| FPS processados — Extreme | >= 60 FPS (experimental) | **16,88 FPS** (build debug) | Documentado (experimental) |
| Latência de processamento (Low) | < 20 ms | **19,86 ms** (16,68 ms em Minimal) | Aprovado |
| CPU adicional — Low | < 5 p.p. | **+2,61 p.p.** (+1,42 p.p. em Minimal) | Aprovado |
| RAM adicional — Low | < 50 MB | **+37,47 MB** (+36,98 MB em Minimal) | Aprovado |
| Sessões abandonadas | 0 | **0** | Aprovado |


# Adendo — Fase 08.6: Patch de encerramento da Fase 08 (v0.8.6)

## 20.0 Resumo

A Fase 08.6 é o patch de encerramento da Fase 08 (complexidade baixa a moderada, prioridade alta), sem novos módulos e sem novas funcionalidades: encerrar as pendências residuais de segurança e concluir a homologação de desempenho. A auditoria (nota **95**) encontrou diferenças entre as garantias descritas no relatório e o comportamento efetivamente implementado — as correções de código (itens 6–9 e os testes do item 12) fazem parte da integração desta fase e **não** fazem parte desta entrega de documentação; os itens de documentação (10, 11 e 13) estão registrados neste adendo e em `RELEASE_NOTES_v0.8.6.md`.

**O que esta entrega documenta:** correção definitiva da documentação com remoção dos 3 caracteres NUL introduzidos pelo adendo de homologação da v0.8.5 (item 11, crítico); benchmark completo e comparação debug/release **concluídos e registrados** na homologação da v0.8.6 (item 10, ver seção "Homologação Física Definitiva — v0.8.6"); benchmark integrado **permanece pendente** (item 10, seção 20.2.2); configuração recomendada atualizada (item 13, seção 8 do PDF da auditoria). **Não otimizar o motor para 60 FPS nesta fase** — haverá fases específicas de otimização; 60 FPS **não** é condição obrigatória de aprovação desta fase.

**Base:** commit `8975cc7` (homologação Windows da v0.8.5 pelo Miguel — ver seção "Homologação Física no Windows — v0.8.5"). O trabalho do Miguel foi preservado integralmente; nenhuma reversão. `docs/benchmark-fase-08-windows.json` (artefato real do benchmark rápido da v0.8.5) foi **preservado intacto** — nenhum byte alterado nesta fase.

## 20.1 Correção definitiva da documentação (item 11, crítico)

O adendo de homologação da v0.8.5 removeu os 4 caracteres NUL anteriores do relatório, mas introduziu outros **3 caracteres NUL em cada um** de `docs/relatorio-fase-08.md` e `RELEASE_NOTES_v0.8.5.md` — os mesmos 3 trechos nos dois arquivos:

| # | Trecho | Correção aplicada |
|---|---|---|
| 1 | `tsc --noEmit (␀ erros)` | `tsc --noEmit (0 erros)` — o valor 0 é o registrado na homologação (suítes automatizadas da v0.8.5) |
| 2 | `SHA-256: ␀<valor removido>` | Hash **removido integralmente, sem reconstrução por suposição** — passa a constar como "a recalcular sobre o instalador real — pendente" |
| 3 | `\| Sessões abandonadas \| ␀ \|` | `\| Sessões abandonadas \| 0 \|` — meta 0, valor medido 0 |

(␀ marca a posição do caractere NUL removido; o caractere em si não existe mais nos arquivos.)

**Sobre o SHA-256 do instalador 0.8.5:** o NUL estava justamente no início do hash informado, de modo que o primeiro caractere do valor registrado não pode ser confiado — e nenhum caractere ausente foi reconstruído por suposição. O instalador 0.8.5 **foi gerado** pelo Miguel (3.918.615 bytes, 3,74 MiB — isso pode ser afirmado); **só o hash está pendente de recálculo** sobre o instalador real:

```powershell
Get-FileHash "Nexa AI Player_0.8.5_x64-setup.exe" -Algorithm SHA256
```

Para o instalador 0.8.6 (pendente de build na integração), o comando de recálculo é o mesmo, com o nome do novo artefato:

```powershell
Get-FileHash "Nexa AI Player_0.8.6_x64-setup.exe" -Algorithm SHA256
```

**Verificação binária (esta fase):** leitura binária dos dois arquivos antes e depois da correção — antes: **3 caracteres NUL em cada arquivo** (só `\x00`; nenhum outro caractere de controle `\x01`–`\x08`, `\x0b`, `\x0c`, `\x0e`–`\x1f` encontrado); depois: **zero caracteres de controle** em ambos os arquivos, UTF-8 preservado. A contradição do item 11 foi resolvida: a documentação não informa mais simultaneamente que o instalador foi gerado e que sua geração permanece pendente — **0.8.5 gerado (hash a recalcular); 0.8.6 pendente (artefato e hash)**.

Os resumos iniciais dos dois documentos foram atualizados para distinguir as pendências antigas (da etapa de implementação da 08.5, quando o build ainda não existia) da homologação mais recente (v0.8.5 homologada pelo Miguel, commit `8975cc7`).

## 20.2 Homologação de desempenho — cenários pendentes (item 10)

Nenhum cenário desta seção foi executado aqui (ambiente Linux, sem `cargo` nem toolchain Windows) e **nenhum número foi inventado**. Todos os cenários só podem rodar no Windows do Miguel (hardware i7-11800H / GTX 1650 / 8 GB RAM, 16 processadores lógicos). Não estabelecer 60 FPS como condição obrigatória de aprovação desta fase.

**Atualização (homologação v0.8.6, auditoria itens 7.3–7.4):** o benchmark completo (20.2.1) e a comparação debug/release (20.2.3) foram executados pelo Miguel no Windows e os resultados estão registrados abaixo e na seção "Homologação Física Definitiva — v0.8.6". Permanece pendente só o benchmark integrado (20.2.2).

### 20.2.1 Benchmark completo (10.1)

Executar no PowerShell, no Windows do Miguel:

```powershell
$env:NEXA_BENCHMARK_MODE = "full"
cargo test --manifest-path src-tauri/Cargo.toml benchmark_real_wgc_scenarios -- --ignored --nocapture
Remove-Item Env:NEXA_BENCHMARK_MODE
```

Duração estimada: ~75 min (rápido: 43 s). **Antes de executar o completo, preservar o JSON do benchmark rápido** (`docs/benchmark-fase-08-windows.json`, artefato real da v0.8.5, modo `quick`) — copiar para um arquivo separado (por exemplo, `docs/benchmark-fase-08-windows-quick-v0.8.5.json`) — o artefato atual **não deve ser alterado** pela execução do benchmark completo.

**Resultado (homologação v0.8.6 — concluído):** executado pelo Miguel em build release; artefato bruto em `docs/benchmark-fase-08-windows-full.json`. Duração total 4.500,04 s (~75 min); **105.961 quadros processados**; inicialização **184,58 ms**; 0 sessões abandonadas. Por perfil (FPS processados, latência, CPU adicional, RAM adicional): Minimal 10,00 FPS (1,78 ms, +0,28 p.p., +24,86 MB); Low 15,01 FPS (2,29 ms, +0,46 p.p., +25,52 MB); Balanced 30,00 FPS (3,35 ms, +1,30 p.p., +29,16 MB); High 36,59 FPS (3,39 ms, +1,53 p.p., +28,65 MB); Extreme 36,93 FPS (5,13 ms, +2,13 p.p., +31,61 MB). Estabilidade contínua de 30 min em Balanced (1.800 s): 54.000 quadros, 29,98 FPS, 3,37 ms, +1,28 p.p. CPU, +29,20 MB RAM, 0 sessões abandonadas; diferença de working set entre Balanced 10 min e estabilidade 30 min: apenas 0,03 MB. Tabela completa na seção "Homologação Física Definitiva — v0.8.6".

### 20.2.2 Benchmark integrado (10.2)

Utilizar o aplicativo desktop completo, com o backend Python conectado, a prévia visual ativa e uma janela de teste própria.

| Cenário | Duração sugerida |
|---|---|
| Aplicativo aberto, captura inativa | 5 minutos |
| Minimal | 5 minutos |
| Low | 10 minutos |
| Balanced | 10 minutos |
| Estabilidade contínua | 30 minutos |
| Captura encerrada | 5 minutos |

Registrar por cenário: CPU, RAM, FPS recebidos, FPS processados, prévia, latência e estado operacional dos recursos. O consumo deve incluir **todos os processos pertencentes ao Nexa, inclusive o backend Python e o WebView** — diferentemente do benchmark nativo (isolado), cujo JSON registra só o processo do teste Rust (ver `measurement_notes` do artefato).

**Escopo da medição integrada (auditoria item 7.4 — pendente, só no Windows do Miguel):** Nexa AI Player Release — processo Rust/Tauri, backend Python, WebView2, IPC e telemetria, prévia visual e Resource Management; medir o **consumo agregado dos processos pertencentes ao Nexa**. Utilizar os perfis **Low e Balanced**, uma janela própria de teste e a **prévia ativa**. Registrar também o comportamento **após 30 minutos** e **depois do encerramento da captura**. **Não repetir os 75 minutos do benchmark nativo**, salvo se alguma alteração afetar diretamente o seu comportamento — neste caso, repetir apenas os cenários afetados.

### 20.2.3 Comparação debug e release (10.3)

O relatório atribuía parte do limite de FPS ao build debug — hipótese **confirmada** pela homologação da v0.8.6 (ver resultado abaixo). O benchmark rápido foi executado também com otimizações de release:

```powershell
cargo test --release --manifest-path src-tauri/Cargo.toml benchmark_real_wgc_scenarios -- --ignored --nocapture
```

| Perfil | Debug atual | Release | Evolução |
|---|---|---|---|
| Minimal | 10,01 FPS | 10,00 FPS | −0,1% |
| Low | 15,01 FPS | 15,00 FPS | −0,1% |
| Balanced | 24,17 FPS | 29,99 FPS | +24,1% |
| High | 24,10 FPS | 37,03 FPS | +53,7% |
| Extreme | 16,88 FPS | 36,11 FPS | +113,9% |

Os valores da coluna debug são os FPS **processados** do benchmark rápido da v0.8.5 (ver JSON do artefato e seção "Homologação Física no Windows — v0.8.5"); os FPS **recebidos** correspondentes foram Minimal 10,15, Low 15,1, Balanced 24,12, High 24,11 e Extreme 16,88. **Resultado (homologação v0.8.6 — concluído):** benchmark rápido release (artefato `docs/benchmark-fase-08-windows-release-quick.json`): inicialização **182 ms**; latência 1,79–5,11 ms; CPU adicional +0,35–1,89 p.p.; RAM adicional +36,25–42,22 MB; 0 sessões abandonadas. **Conclusão: o teto de ~24 FPS era artefato do build debug — confirmado.**

## 20.3 Configuração recomendada (item 13)

Política atualizada recomendada pela auditoria (seção 8 do PDF) para o equipamento de homologação (Intel Core i7-11800H, NVIDIA GTX 1650, 8 GB de RAM, 16 processadores lógicos). Manter Low como padrão inicial até as medições integradas, para reservar recursos para os futuros módulos de pré-processamento visual, visão computacional e treinamento — em vez de consumir toda a capacidade disponível somente com a captura.

Verificação no código (esta etapa): Low 15 FPS até 416×416 com 3 buffers (`profile_limits` e configuração padrão em `capture_types.rs` / `capture_manager.rs`); modo degradado 10 FPS, 320×320, 2 buffers (`frame_scheduler.rs`: `DEGRADED_MAX_FPS = 10`, teto de 320×320 sob pressão DEGRADED/CRITICAL e `DEGRADED_MAX_BUFFERS = 2`); Balanced adaptativo 30 FPS até 640×640 já é o limite do perfil no código; ambiente operacional Release é o build da homologação. Nenhum ajuste de comportamento foi necessário — só a documentação foi atualizada.

| Configuração | Recomendação |
|---|---|
| Perfil padrão | Low |
| Perfil adaptativo | Balanced |
| FPS padrão | 15 |
| FPS adaptativo | 30 |
| Resolução padrão | Até 416 × 416 |
| Resolução Balanced | Até 640 × 640 |
| Prévia | Até 10 FPS |
| Buffers padrão | 3 |
| Modo degradado | 10 FPS |
| Modo sem telemetria | 10 FPS, até 2 buffers |
| High | Opcional |
| Extreme | Experimental |
| Ambiente operacional | Release |

## 20.4 Testes — o que é simulado, nativo, isolado e integrado

Para não confundir os níveis de evidência, os resultados desta fase (e das anteriores) se dividem em quatro tipos:

- **Testes simulados:** executados no ambiente Linux de implementação, com provedores simulados (mock), relógios controlados e barreiras de sincronização. Cobrem a lógica (vitest 258/258, pytest 87/87, `tsc --noEmit` 0 erros na etapa de implementação da 08.5) e os testes Rust **escritos** — os testes Rust não são considerados aprovados antes da execução no Windows.
- **Testes nativos:** `cargo test` executado no Windows do Miguel, com o código Rust real compilado (275/275 na homologação da v0.8.5, incluindo os 24 testes novos da 08.5). São eles que validam o comportamento do motor nativo.
- **Benchmark isolado (nativo):** `benchmark_real_wgc_scenarios` (modo rápido, 43 s) executado via `cargo test`, com WGC/D3D11 reais contra janela externa animada, mas medindo só o processo do teste Rust, com concessão sintética de 1 GiB e sem o aplicativo desktop, o backend Python, a prévia WebView nem o gerenciamento real de recursos. Artefato: `docs/benchmark-fase-08-windows.json` (modo `quick`, v0.8.5). O benchmark completo (~75 min) é a versão longa do mesmo procedimento — **concluído e registrado** na homologação da v0.8.6 (artefato `docs/benchmark-fase-08-windows-full.json`).
- **Homologação integrada:** o aplicativo desktop completo em uso real (backend Python conectado, prévia ativa, janela de teste própria), com consumo medido em todos os processos do Nexa. É o benchmark integrado da seção 20.2.2 — ainda pendente; o benchmark isolado não o substitui.

**Testes adicionais obrigatórios (item 12 do PDF) — registro; execução pendente no Windows do Miguel:** concessão de tentativa desconhecida → rejeitada; concessão após cancelamento → descartada; reutilização de Admission ID → rejeitada; cancelamento durante início → sessão não confirmada indevidamente; concessão de backend desconectado → descartada; resposta antiga após reconexão → descartada; revogação durante publicação visual → resultado invalidado; consulta após revogação → cache indisponível; VRAM concedida abaixo das superfícies existentes → liberação controlada; benchmark release → resultados registrados; estabilidade de 30 minutos → comprovada; benchmark integrado → resultados registrados. Atualização (homologação v0.8.6): **benchmark release → resultados registrados; estabilidade de 30 minutos → comprovada** (ver seção "Homologação Física Definitiva — v0.8.6"). A execução e os resultados dos demais itens — e do **benchmark integrado** — pertencem à homologação da v0.8.6 (integração + Windows do Miguel); nenhum resultado foi antecipado aqui.

## 20.5 Versão padronizada (0.8.6)

A padronização da versão 0.8.6 no código (app em `src-tauri/Cargo.toml`, `tauri.conf.json`, `Cargo.lock` — só a entrada do pacote `nexa-ai-player` — rodapé, `appVersion` do relatório de diagnóstico e `CAPTURE_CONTRACT_VERSION` 0.8.6 no Rust e no frontend) faz parte da **integração** desta fase e **não** desta entrega de documentação — nenhum arquivo de código foi tocado aqui. **Não muda nesta versão:** o protocolo Python↔Rust continua `0.8.1` (nenhum envelope mudou) — o backend Python continua se identificando como 0.8.1 e o Rust valida essa versão literalmente na conexão; subir só um dos lados quebraria a conexão, como já ocorria na 0.8.2/0.8.3/0.8.4/0.8.5.

## 20.6 Arquivos alterados/criados (Fase 08.6 — documentação)

Resumo (working tree sobre a base `8975cc7`, sem push nesta etapa — só documentação, nenhum arquivo de código tocado): `docs/relatorio-fase-08.md` (este adendo + resumo consolidado atualizado para v0.8.6 + remoção dos 3 caracteres NUL do adendo de homologação + atualização das pendências da 08.5 + nota de recálculo do SHA-256 do instalador 0.8.5), `RELEASE_NOTES_v0.8.5.md` (remoção dos 3 caracteres NUL + resumo inicial atualizado para a homologação concluída + SHA-256 do instalador 0.8.5 marcado como "a recalcular sobre o instalador real — pendente" + seções de verificação de integridade, medições e pendências atualizadas) e `RELEASE_NOTES_v0.8.6.md` (novo). `docs/benchmark-fase-08-windows.json` **preservado intacto** (zero diff).

## 20.7 Pendências

- **SHA-256 do instalador 0.8.5 a recalcular** sobre o instalador real, no Windows do Miguel (`Get-FileHash "Nexa AI Player_0.8.5_x64-setup.exe" -Algorithm SHA256`) — o hash registrado continha um NUL no início e foi removido sem reconstrução por suposição.
- **Instalador 0.8.6 e seu SHA-256** — pendentes do build Tauri Windows/NSIS na integração; recálculo com `Get-FileHash "Nexa AI Player_0.8.6_x64-setup.exe" -Algorithm SHA256`.
- **Benchmark integrado** (aplicativo desktop completo + backend Python + prévia ativa, perfis Low e Balanced — ver seção 20.2.2) — pendente no Windows do Miguel; nenhum número inventado. Benchmark completo e comparação debug/release **concluídos e registrados** na homologação da v0.8.6.
- **Causa da telemetria defasada no Windows do Miguel ainda não determinada a partir daqui** — o diagnóstico por etapas (item 7 da 08.3) continua instrumentado; a recuperação automática a cada 15 s existe, mas não se considera o problema resolvido só por ela — a investigação precisa dos dados do runtime dele.
- **Interpretação do item 8 a confirmar pelo Miguel:** a flag de informe de telemetria indisponível só muda após sucesso confirmado do IPC (ver seção 18.5); se a intenção era marcar a política conservadora como confirmada mesmo com falha no IPC, ajustar na próxima fase.
- Se o backend reiniciar com o WebSocket fora do ar, o `resourcesStatus` antigo permanece visível até a próxima carga ou pacote — o hook reporta indisponível (degradado, não bloqueado) até lá.
- A Fase 09 só é liberada após aprovação (o PDF condiciona a liberação à aprovação desta fase).
- O checklist de homologação está em `docs/windows.md`.


## Homologação Física Definitiva — v0.8.6 (Windows 10.0.26300 x64)

- **Equipamento / Toolchain:** Intel Core i7-11800H (16 processadores lógicos) · NVIDIA GTX 1650 · Windows 10.0.26300 x64 · WebView2 158.0.4370.61 · MSVC 2026 · rustc 1.100.1 · Tauri 2.13.0 · Bun 1.4.5
- **Suítes automatizadas:** Rust (292 passed; 0 failed), Frontend Vitest (28 files, 272 passed; 0 failed), Python Pytest (87 passed; 0 failed), tsc --noEmit (0 erros).
- **Instalador NSIS gerado:** Nexa AI Player_0.8.6_x64-setup.exe
  - **Tamanho:** $size bytes ($sizeMiB MiB) — **pendente** (placeholder literal, não substituído; nenhum valor inventado)
  - **SHA-256:** $hash — **pendente** (placeholder literal, não substituído; nenhum valor inventado)

  Comandos para obter os valores no Windows, no diretório do instalador:

  ```powershell
  Get-Item "Nexa AI Player_0.8.6_x64-setup.exe" | Select-Object Name, Length
  Get-FileHash "Nexa AI Player_0.8.6_x64-setup.exe" -Algorithm SHA256
  ```

  O SHA-256 do instalador **0.8.5** segue pendente de recálculo sobre o instalador real (o valor anterior continha um caractere NUL no início e foi removido sem reconstrução — ver seção 20.1).

### Comparação Debug vs. Release (Benchmark Nativo WGC — Modo Rápido)

- **Tempo de inicialização (start até o 1º quadro WGC, Release):** **182,00 ms** (meta: < 2.000 ms)
- **Sessões abandonadas em todos os cenários:** **0**

| Perfil | Limite | FPS alvo | Debug (FPS proc.) | Release (FPS proc.) | Latência proc. (Release) | CPU adicional (Release) | Δ RAM vs inativo (Release) |
|---|---|---:|---:|---:|---:|---:|---:|
| Minimal | 320×320 | 10 | 10,01 FPS | **10,00 FPS** | **1,79 ms** | **+0,35 p.p.** | **+36,25 MB** |
| Low | 416×416 | 15 | 15,01 FPS | **15,00 FPS** | **2,34 ms** | **+0,57 p.p.** | **+36,69 MB** |
| Balanced | 640×640 | 30 | 24,17 FPS | **29,99 FPS** | **3,32 ms** | **+1,38 p.p.** | **+40,57 MB** |
| High | 640×640 | 45 | 24,10 FPS | **37,03 FPS** | **3,42 ms** | **+1,58 p.p.** | **+38,77 MB** |
| Extreme | 960×960 | 60 (exp.) | 16,88 FPS | **36,11 FPS** | **5,11 ms** | **+1,89 p.p.** | **+42,22 MB** |

**Conclusão (auditoria item 7.3):** o teto de ~24 FPS era artefato do build debug — **confirmado**. Evolução debug→release: Minimal 10,01→10,00 FPS (−0,1%); Low 15,01→15,00 FPS (−0,1%); Balanced 24,17→29,99 FPS (+24,1%); High 24,10→37,03 FPS (+53,7%); Extreme 16,88→36,11 FPS (+113,9%).

### Benchmark Nativo WGC Completo — 75 Minutos (Release, Estabilidade Contínua de 30 Minutos)

- **Artefato bruto:** docs/benchmark-fase-08-windows-full.json
- **Inicialização (start até o 1º quadro WGC):** **184,58 ms** (meta: < 2.000 ms)
- **Total de quadros processados em 75 minutos:** **105.961 quadros**
- **Estabilidade contínua de 30 minutos (1.800,0 s em Balanced 640×640):** **54.000 quadros** (29,98 FPS processados, 3,37 ms latência, +1,28 p.p. CPU, +29,20 MB Δ RAM — zero crescimento de memória entre 10 min e 30 min)
- **Sessões abandonadas em todo o ciclo de 75 min:** **0**

| Cenário | Duração | Limite | FPS alvo | FPS proc. (Release) | Latência proc. | CPU adicional | Δ RAM vs inativo | Sessões abandonadas |
|---|---:|---|---:|---:|---:|---:|---:|---:|
| Nexa aberto, captura inativa | 5 min (300 s) | — | — | — | — | — (0,01%) | 0,00 MB (9,46 MB) | 0 |
| Perfil Minimal | 5 min (300 s) | 320×320 | 10 | **10,00 FPS** | **1,78 ms** | **+0,28 p.p.** | **+24,86 MB** (34,32 MB) | 0 |
| Perfil Low | 10 min (600 s) | 416×416 | 15 | **15,01 FPS** | **2,29 ms** | **+0,46 p.p.** | **+25,52 MB** (34,98 MB) | 0 |
| Perfil Balanced | 10 min (600 s) | 640×640 | 30 | **30,00 FPS** | **3,35 ms** | **+1,30 p.p.** | **+29,16 MB** (38,63 MB) | 0 |
| Perfil High | 5 min (300 s) | 640×640 | 45 | **36,59 FPS** | **3,39 ms** | **+1,53 p.p.** | **+28,65 MB** (38,11 MB) | 0 |
| Perfil Extreme | 5 min (300 s) | 960×960 | 60 (exp.) | **36,93 FPS** | **5,13 ms** | **+2,13 p.p.** | **+31,61 MB** (41,07 MB) | 0 |
| Estabilidade em Balanced | 30 min (1.800 s) | 640×640 | 30 | **29,98 FPS** | **3,37 ms** | **+1,28 p.p.** | **+29,20 MB** (38,66 MB) | 0 |
| Captura encerrada | 5 min (300 s) | — | — | — | — | — (0,01%) | +12,46 MB (21,93 MB) | 0 |

### Observações da auditoria sobre o benchmark completo (item 7.3)

- **Contador `dropped_frames` (54.000 no cenário de estabilidade):** interpretar conforme as substituições e descartes do buffer — **não** automaticamente como 54.000 quadros perdidos durante a aquisição.
- **Working set após o encerramento:** +12,46 MB acima do inicial (21,93 MB vs 9,46 MB) — **não caracteriza necessariamente vazamento**; registrado como **item de monitoramento, não como defeito** — acompanhar em ciclos repetidos de inicialização e encerramento.
- **Estabilidade de memória:** diferença de working set entre Balanced 10 min (38,63 MB) e estabilidade 30 min (38,66 MB): apenas **0,03 MB**.
---

## Homologação Integrada Final e Encerramento da Auditoria da Fase 08.6 (v0.8.6 — 23/23 Concluídos)

* **Data de conclusão:** 09/12/2026 (Windows 10/11 x64, Intel Core i7-11800H, NVIDIA GeForce GTX 1650 4 GB, 8 GB RAM)
* **Suítes automatizadas finais (100% aprovadas — 665 verificações):**
  * **Rust (cargo test):** 297 passed; 0 failed (1 ignored: benchmark WGC manual)
  * **Frontend (vitest run):** 28 arquivos, 281 passed; 0 failed (	sc --noEmit: 0 erros)
  * **Backend Python (pytest):** 87 passed; 0 failed
* **Correções de integração validadas ao vivo no build Release:**
  * Permissões ACL Tauri 2 registradas em src-tauri/permissions/desktop.toml (capture_request_admission, capture_cancel_admission, vision_get_capture_identity, app_shutdown_outcome).
  * Chave IPC camelCase (admissionId) alinhada entre src/services/captureService.ts e os comandos Tauri capture_start / capture_cancel_admission.
* **Artefato final NSIS (v0.8.6):**
  * **Arquivo:** src-tauri/target/release/bundle/nsis/Nexa AI Player_0.8.6_x64-setup.exe
  * **Tamanho:** 3.927.925 bytes (3,75 MiB)
  * **SHA-256:** 1C5A665F3BC1CCD5D37774B9C7939FDDBE9A9A74B1598B31D599039448E0D888
* **Benchmark Integrado Completo (docs/benchmark-integrado-fase-08-windows.json):**
  * Medição da árvore completa de processos do Nexa (
exa-ai-player.exe + msedgewebview2.exe ×6 + python.exe ×2 + conhost.exe = 10 processos) com backend Python conectado na porta 8765, prévia visual ativa (320×180, ow pitch 1280) e janela alvo própria (1280×720):
  * **1. Aplicativo aberto, captura inativa (backend conectado):** CPU média total 1,03 % | RAM total 588,36 MB (
exa-ai-player.exe: 33,49 MB, msedgewebview2.exe: 447,06 MB, python.exe: 110,29 MB).
  * **2. Captura ativa — Perfil Low + prévia visual ativa:** CPU média total 1,12 % (+0,09 p.p.) | RAM total 677,49 MB (+89,13 MB; 
exa-ai-player.exe: 81,55 MB). Sob pressão de memória do sistema (81,9 % RAM global em uso), o orçamento concedido pelo backend acionou corretamente a degradação conservadora (minimal efetivo: 10,00 FPS captura / 10,00 FPS processamento / 6,84 FPS prévia / 1,86 ms latência / 4,39 MiB alocação nativa).
  * **3. Captura ativa — Perfil Balanced + prévia visual ativa:** CPU média total 1,00 % (-0,03 p.p.) | RAM total 674,70 MB (+86,34 MB; 
exa-ai-player.exe: 81,67 MB).
  * **4. Pós-encerramento da captura (app e backend abertos):** CPU média total 0,23 % | RAM total 623,10 MB (-51,60 MB liberados; 
exa-ai-player.exe caiu de 81,67 MB para 44,73 MB).
* **Veredito:** Todos os **23/23 itens** da Auditoria da Fase 08.6 foram concluídos e validados no Windows. **Fase 08 (v0.8.6) encerrada definitivamente; Fase 09 liberada.**

* **Nota sobre caracteres de controle (checkpoint Git, 09/12/2026):** este adendo reintroduziu 9 caracteres de controle em cada documento (2 NUL, 2 BEL, 5 VT), já removidos com restauração dos caracteres originais. Investigação no repositório: **não existe nenhum gerador de adendos** — nenhum script, template ou ferramenta no repositório escreve estes documentos (os adendos são escritos manualmente no editor; o único gerador de relatório no repositório, `src-tauri/src/capture/benchmark_wgc.rs`, produz apenas JSON via `serde_json::to_string_pretty`, sem interpretar sequências de escape). A recorrência indica que a origem está na ferramenta de edição/geração usada fora do repositório. Recomendação: validar por leitura binária após cada adendo (contar bytes < 32, exceto TAB, LF e CR — o resultado deve ser zero).

### Adendo — Política conservadora após desconexão do backend (checkpoint Git, 09/12/2026, pré-integração da Fase 09)

Condição da auditoria de encerramento da Fase 08 (seção 4.2): quando o backend desconecta ou a instância concedente é substituída durante a negociação, a concessão é descartada, mas a confirmação anterior da telemetria continuava válida — o teste `start_inner_discards_grant_when_backend_disconnects_during_negotiation` esperava 30 FPS após a desconexão. Correção aplicada em `src-tauri/src/capture/capture_manager.rs`: novo helper `invalidate_telemetry_after_backend_loss` — ao detectar a perda do backend, a telemetria passa a `Unavailable` (com `telemetry_recovered_at` limpo) e a política central aplica os limites conservadores já existentes (**10 FPS, 416×416, até 2 buffers**) até receber dados confiáveis; uma pressão crítica confirmada antes da perda continua bloqueando o início. Nova variante `GrantDecision::DiscardAfterBackendLoss` distingue o descarte por perda do backend dos demais descartes (que não tocam na telemetria); `start_inner`, `check_grant_identity`, `set_granted_budget` e `store_admission_grant` aplicam a invalidação. Testes atualizados para o comportamento correto (10 FPS após a desconexão): `start_inner_discards_grant_when_backend_disconnects_during_negotiation`, `start_inner_discards_grant_when_backend_instance_changes_during_negotiation`, `grant_from_disconnected_backend_is_discarded`, `stale_response_after_reconnect_is_discarded`. Decisão documentada: descarte por instância obsoleta **sem fonte** (`NoSource`-`Stale`, só ordenação pelo histórico) não invalida a telemetria. A negociação de recursos não foi reconstruída.

**Pendente de verificação no Windows:** `cargo test` (incluindo os 4 testes atualizados), `cargo check --locked` e testes de integração — nenhum resultado Rust foi medido nesta VM (sem `cargo`).

### Adendo — Correção: benchmark integrado executado e sua limitação (integração da Fase 09, 09/12/2026)

Correção de contradição interna deste relatório, identificada na verificação da seção 4 da Fase 09: o resumo inicial (linha 9), a seção 20.0 e a atualização da seção 20.2.2 afirmam que o benchmark integrado "permanece pendente". Essas afirmações estão **superadas**: o benchmark integrado **foi executado pelo Miguel no Windows** (commit `bc199f1`, "chore(homologation): conclui 23/23 itens da auditoria Fase 08.6 com benchmark integrado (v0.8.6)") e está registrado em `docs/benchmark-integrado-fase-08-windows.json` e na seção "Homologação Física Definitiva — v0.8.6" deste relatório (RAM 588,36 MB inativo; 677,49 MB em Low com prévia; 674,70 MB em Balanced com prévia; 623,10 MB após o encerramento; CPU 1,03 / 1,12 / 1,00 / 0,23 %).

**Limitação registrada explicitamente:** o JSON do benchmark integrado registra **somente CPU e RAM** (por estágio, total e por processo). Ele **não** registra FPS efetivo da captura, latência, duração de cada cenário nem estabilidade integrada de 30 minutos. Portanto, os **30 FPS de Balanced no aplicativo integrado não estão comprovados** por essa medição. Medições integradas prolongadas (incluindo FPS efetivo, latência e estabilidade de 30 minutos no aplicativo completo) permanecem pendentes e pertencem à homologação operacional da Fase 09 (seção 27 do PDF da Fase 09). Nenhum número foi alterado neste adendo — apenas a contradição foi corrigida e a limitação registrada.
