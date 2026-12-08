# Nexa AI Player — Release Notes v0.8.4

**Data:** 2026-12-08
**Plataforma:** Windows x64 (NSIS Setup)
**Artefato:** `Nexa AI Player_0.8.4_x64-setup.exe` — **pendente** (tamanho a preencher após o build)
**SHA-256:** **pendente** (hash a preencher após o build)

> **Nota:** o build Tauri (alvo Windows NSIS) não foi executado nesta etapa — o ambiente de implementação é Linux e não possui `cargo`/toolchain Rust nem alvo Windows. O artefato e o hash serão preenchidos após o build na máquina Windows. Nada aqui foi inventado: sem build, não há tamanho nem hash.

---

## O problema (Fase 08.4 — consolidação final dos contratos operacionais e isolamento dos consumidores visuais)

A v0.8.3 deixou as garantias de segurança e estabilidade efetivas na prática, mas a auditoria da Fase 08.4 (nota 92/100) encontrou que vários componentes ainda não respeitavam as mesmas regras operacionais, independentemente do caminho pelo qual eram acessados: o `tick` recalculava a configuração sem revalidar o orçamento concedido, desfazendo reduções; o orçamento só era negociado depois que a sessão gráfica já existia; a estimativa de VRAM usava a resolução processada em vez das dimensões nativas; as concessões não carregavam a identidade da sessão; o modo degradado nascia tratando ausência de dados como normalidade; o novo consumidor de quadros do Vision Manager não passava pela verificação de revogação da autorização; o Vision Manager experimental iniciava junto com o app; o encerramento podia travar num bloqueio após o timeout; o redimensionamento podia alternar entre duas configurações; e a confirmação de prévia ainda aceitava identidade parcial. Além disso, a homologação nativa da v0.8.3 ainda não havia sido concluída no Windows.

## Diagnóstico

* **Orçamento sobrescrito (item 6, crítico):** `set_granted_budget` reduzia a configuração quando o custo excedia o orçamento, mas o `tick` recalculava por perfil/pressão/telemetria sem repetir a validação — e `BudgetExceeded` não tinha caminho de liberação quando um orçamento suficiente chegava.
* **Negociação tardia (item 7):** o frontend chamava `startCapture` e só depois informava a inicialização ao Resource Registry; INITIALIZING registrava concessão zero e a concessão efetiva só ocorria em ACTIVE — o orçamento não funcionava como condição de admissão.
* **Estimativa de VRAM (item 7.1):** `estimateCaptureVramMb` usava a resolução processada (640×360 → 4,39 MiB no exemplo do PDF), mas o WGC trabalha com as dimensões nativas (1920×1080 → 39,55 MiB, 5 superfícies equivalentes).
* **Concessões sem identidade (item 7.2):** `capture_set_resource_budget` não recebia a sessão beneficiada; `applyGrantedBudget` não confirmava se a geração ainda era a da sessão ativa ao aplicar; a reserva não acompanhava mudanças de configuração ou dimensões nativas.
* **Modo degradado (item 8):** `telemetry_unavailable` nascia `false` e `resource_state` nascia `Normal` — ausência de dados era lida como normalidade; o buffer era limitado só em bytes, não em posições; `reportBackendUnavailable` marcava o informe como feito antes da confirmação do IPC.
* **Consumidor sem portão (item 9, crítico):** `latest_frame_for_consumer`, usado pelo Vision Manager, só verificava se havia sessão CAPTURING — sem a verificação de revogação que `get_preview_frame` já fazia.
* **Vision Manager (item 10, alta):** o módulo experimental implementado no commit `8fff66c` iniciava sua infraestrutura de fundo na inicialização do app e consultava `latest_frame_for_consumer` antes de verificar se estava em execução — acessos e clonagens desnecessárias mesmo com o processamento inativo. O modo LocalModelPipeline reutiliza o analisador espacial nativo: trocar o nome do modelo não significa executar um modelo treinado.
* **Encerramento (item 11):** `shutdown_with_timeout` mantinha o handle após timeout (08.3), mas tentava `self.inner.lock()` logo depois — se a thread travada mantinha o bloqueio, o encerramento aguardava indefinidamente; e não havia nova tentativa coordenada quando a captura retornava STOP_TIMEOUT.
* **Redimensionamento (item 12):** após a janela de 500 ms, a geometria externa podia reconfigurar o frame pool de volta ao tamanho anterior — alternância repetitiva entre duas configurações.
* **Métricas (item 13):** `PreviewConfirmation` tinha os três campos de identidade como `Option` no comando IPC, permitindo confirmação parcial.

## Principais Melhorias e Correções

### 1. Política central de configuração efetiva (item 6, crítico)

* Nova política central `resolve_effective_config` (perfil solicitado + pressão + telemetria + orçamentos RAM/VRAM concedidos + dimensões nativas): todos os caminhos que alteram a configuração (`start`, `tick`, `set_granted_budget`, `apply_resource_state`, `update_config`, `report_backend_unavailable`) usam a mesma política — o `tick` não desfaz mais a redução do orçamento.
* `BudgetExceeded` ganhou caminho de liberação: orçamento recuperado reavalia a suspensão, sem anular outros motivos (pausa manual, pressão crítica).

### 2. Negociação de recursos antes da captura (item 7)

* Fluxo novo: estimar custo → negociar orçamento → criar sessão autorizada. O frontend estima o custo via Rust, informa INITIALIZING **aguardado** com a estimativa, aplica a concessão com identidade e novas tentativas, e só então chama `capture_start`. Backend indisponível → política local conservadora (degradada), sem concessão. Concessão insuficiente → tenta a degradada; nem ela cabendo → recusa com mensagem clara e libera a reserva.
* Python: INITIALIZING agora **concede** (limitado ao restante, `operational=False`) e vale como admissão até ACTIVE; `budget_revision` incrementa só quando a concessão muda; a entrada do consumidor carrega `session_id`/`session_generation`/`budget_revision`.
* A concessão pré-sessão (negociada antes de existir sessão) é aceita como pendente e vinculada à sessão criada a seguir; concessões identificadas de sessão anterior são descartadas no `start()`.

### 3. Estimativa de VRAM pelo Rust (item 7.1)

* Novo comando IPC `capture_estimate_session_cost(width, height, max_width, max_height, max_buffers) -> { ram_bytes, vram_bytes }` (16 comandos de captura): VRAM sobre as **dimensões nativas** (frame pool 2 nativos + staging 1 nativo), RAM sobre processadas + prévia, overflow → erro. O `estimateCaptureVramMb` do frontend ficou só como fallback claramente marcado — sem dois modelos de cálculo divergindo.

### 4. Concessões com identidade (item 7.2)

* `capture_set_resource_budget` aceita `session_id`, `session_generation`, `budget_revision`, `backend_session_id` (opcionais, snake_case): o Rust descarta concessões de sessão divergente ou revisão obsoleta, com diagnóstico registrado. A reserva (`active_reservation`) é atualizada quando a configuração ou as dimensões nativas mudam.

### 5. Modo degradado finalizado (item 8)

* Telemetria e pressão nascem **desconhecidas** (tri-state no Rust, `null` no frontend) — ausência de dados nunca é normalidade confirmada; a política conservadora vale até a primeira confirmação. `apply_effective_config` reduz também a capacidade do buffer em **posições** (máx. 2 quadros em degradado, mesmo com quadros pequenos).
* `reportBackendUnavailable` só marca o informe como feito **após sucesso confirmado** do IPC, com inicial + 3 novas tentativas (backoff 250/500/1000 ms).

### 6. Portão central de autorização para todos os consumidores (item 9, crítico)

* Novo portão `authorize_frame_delivery` (estado `Capturing`, sem `AuthorizationRevoked`, identidade válida) usado por `get_preview_frame` **e** por `latest_frame_for_consumer` — nenhum consumidor com caminho alternativo. O Vision Manager verifica `Running` e a sessão **antes** de consultar o quadro e revalida a identidade antes de publicar resultados.

### 7. Vision Manager experimental isolado (item 10, alta)

* Nasce **desabilitado** (`enabled: false`, estado `Idle`): o worker da inicialização dorme sem processar — zero quadros consumidos, zero recursos gráficos. Ativação somente via `vision_start` (ação explícita do usuário); `stop()` desliga e nada reativa sozinho (nem retomada automática, nem recurso/orçamento/config).
* Interface rotulada como experimental em tudo: LocalModelPipeline apresentado como analisador espacial, sem modelo treinado; métricas de inferência apresentadas como estimativas, nunca como medições reais. Nada de OpenCV, YOLO, treinamento ou interpretação de objetos.

### 8. Encerramento definitivo (item 11)

* Diagnóstico de shutdown lock-free (`ShutdownDiagnostics`: contador atômico + notas com bloqueio próprio, acessado com `try_lock`) — o registro após timeout não depende mais do bloqueio interno. O `main.rs` tenta `shutdown()` novamente após 500 ms quando a captura retorna `StopTimeout`, antes de finalizar os demais serviços.

### 9. Redimensionamento e gerações (item 12)

* Separação permanente entre geometria externa (`source`, Window Manager) e superfície nativa (`expected_*`, provedor/ContentSize): a reconfiguração guiada pelo provedor não toca mais a geometria externa — fim da alternância entre configurações. `config_generation` só incrementa na reconfiguração do frame pool; quadros processados antigos são invalidados ao mudar a configuração efetiva, mesmo com o pool inalterado.

### 10. Métricas finalizadas (item 13)

* `PreviewConfirmation` com identidade **obrigatória** (`session_id`, `session_generation`, `config_generation`, `sequence`): o comando `capture_note_preview_presented` rejeita chamadas parciais; o frontend rejeita confirmações parciais antes do IPC. Só contam quadros efetivamente servidos e ainda não contabilizados. `presented_frames` é confirmação de desenho no canvas, não apresentação física pelo compositor.

### 11. Versão padronizada (0.8.4)

* App: `src-tauri/Cargo.toml`, `tauri.conf.json`, `Cargo.lock` (só a entrada do pacote `nexa-ai-player`), rodapé (`app-shell.tsx` v0.8.4), `appVersion` do relatório de diagnóstico.
* Contrato de captura: `CAPTURE_CONTRACT_VERSION` 0.8.4 (Rust e frontend).
* **Não mudou:** o protocolo Python↔Rust continua `0.8.1` (`protocol_version` em `config.py`, `EXPECTED_PROTOCOL_VERSION` e `EXPECTED_BACKEND_VERSION` no Rust, `CONTRACT_VERSION`/`expectedVersion` no `backendBridge.ts`, `contract_version` em `schemas/resources.py`, fallback da página de monitoramento) — nenhum envelope mudou. O backend Python continua se identificando como 0.8.1 e o Rust valida essa versão literalmente na conexão (`validate_backend_version`); subir só um dos lados quebraria a conexão — por isso a versão do backend não acompanha a versão do app, como já ocorria na 0.8.2/0.8.3.

## Testes

* **Frontend — 244 testes passando (vitest)**: eram 192; +52 novos (negociação pré-sessão, identidade de concessão, estimativa Rust, modo degradado com telemetria desconhecida, portão de autorização, Vision Manager desabilitado, confirmação de prévia obrigatória, entre outros).
* **Python — 87 testes passando**: eram 80; +7 novos (concessão em INITIALIZING e ordenação por revisão do consumidor `visual_capture`).
* **TypeScript — `tsc --noEmit` limpo, 0 erros** (inclui a correção dos 4 erros pré-existentes em `src/vision/vision-page.tsx` vindos do commit base: `s.models` inexistente em `AppState` e `tone: "ok"` não aceito pelo componente `Status`); **eslint limpo** nos arquivos TS/TSX tocados.
* **`bun run desktop:frontend` com build OK (1,83 s).**
* **Rust — 28 testes novos escritos** (23 do núcleo de captura + 5 do Vision Manager) — **não executados aqui** (sem `cargo` nesta VM; rodar `cargo test` no Windows antes do release). Não considerar aprovados antes da execução.

---

## Verificação de Integridade (PowerShell)

**Pendente** — sem artefato nesta etapa (build Tauri Windows não executado aqui). Após o build, preencher:

```powershell
(Get-FileHash "Nexa AI Player_0.8.4_x64-setup.exe" -Algorithm SHA256).Hash -eq "<SHA-256 do build>"
```

## Medições

Ver `docs/relatorio-fase-08.md` (adendo da v0.8.4) — diagnóstico completo, o que mudou por arquivo, resultados reais desta etapa (vitest, tsc, eslint, pytest, build do frontend desktop) e os cenários de benchmark do item 14 registrados como **pendentes** (Nexa aberto com captura inativa 5 min; Minimal 5 min; Low 10 min; Balanced 10 min; High 5 min; Extreme 5 min se sustentável; estabilidade em Balanced 30 min; captura encerrada 5 min; janela de teste própria com conteúdo conhecido e movimento contínuo; metas: inicialização < 2 s, Low 15 FPS, Balanced 30 FPS sustentáveis, Extreme 60 FPS experimentais, latência < 20 ms, CPU adicional em Low < 5 p.p., RAM adicional em Low < 50 MB, memória gráfica dentro do orçamento, estabilidade 30 min, zero sessões abandonadas/processos/WebSockets adicionais, consumidores experimentais ativos zero por padrão). As medições só podem ser feitas no Windows do Miguel (hardware i7-11800H / GTX 1650 / 8 GB RAM) — **nenhum número foi inventado**. Não é necessário atingir 60 FPS a qualquer custo; a estabilidade de Low e Balanced é mais importante.

## Pendências conhecidas (não bloqueiam o uso)

* **`cargo test` (incluindo os 28 testes Rust novos), `cargo check --locked`, build Tauri Windows/NSIS + SHA-256, testes de integração no Windows e medições reais de desempenho** — pendentes da homologação do Miguel; nenhum número inventado.
* **Causa da telemetria defasada no Windows do Miguel ainda não determinada a partir daqui** — o diagnóstico por etapas (item 7 da 08.3) continua instrumentado para identificar em qual etapa a informação deixa de avançar; a investigação precisa dos dados do runtime dele.
* **Interpretação do item 8 a confirmar pelo Miguel:** a flag de informe de telemetria indisponível só muda após sucesso confirmado do IPC (ver seção 18.5 do relatório); se a intenção era marcar a política conservadora como confirmada mesmo com falha no IPC, ajustar na próxima fase.
* Se o backend reiniciar com o WebSocket fora do ar, o `resourcesStatus` antigo permanece visível até a próxima carga ou pacote — o hook reporta indisponível (degradado, não bloqueado) até lá.
* O checklist de homologação está em `docs/windows.md`.
