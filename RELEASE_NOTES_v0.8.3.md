# Nexa AI Player — Release Notes v0.8.3

**Data:** 2026-12-08
**Plataforma:** Windows x64 (NSIS Setup)
**Artefato:** `Nexa AI Player_0.8.3_x64-setup.exe` — **pendente** (tamanho a preencher após o build)
**SHA-256:** **pendente** (hash a preencher após o build)

> **Nota:** o build Tauri (alvo Windows NSIS) não foi executado nesta etapa — o ambiente de implementação é Linux e não possui `cargo`/toolchain Rust nem alvo Windows. O artefato e o hash serão preenchidos após o build na máquina Windows. Nada aqui foi inventado: sem build, não há tamanho nem hash.

---

## O problema (Fase 08.3 — consolidação definitiva da captura e recuperação operacional)

A v0.8.2 resolveu o bloqueio do espelhamento por falta de telemetria (modo degradado), mas a auditoria da Fase 08.3 encontrou que várias garantias de segurança e estabilidade ainda não eram efetivas — o modo degradado era principalmente um aviso visual sem reduzir a configuração efetiva, a autorização tinha uma janela de concorrência entre leitura da janela e da geração, a retomada manual não revalidava todas as suspensões, o orçamento concedido pelo Resource Engine não determinava as alocações do Capture Manager, a confirmação de prévia não validava a identidade do quadro, e três lacunas de integração ligando o frontend ao Rust/Python ficaram abertas. Além disso, a causa original da telemetria defasada no Windows nunca havia sido investigada por etapas, e as medições quantitativas de desempenho continuavam pendentes.

## Diagnóstico

* **Modo degradado (item 5):** o Capture Manager nascia com `ResourcePressure::Normal` e `telemetry_unavailable` só alterava um campo visível — uma captura podia operar em perfil elevado sem informações confiáveis sobre a pressão de recursos.
* **Estados operacionais (item 6):** o frontend convertia `INITIALIZING` em `NORMAL`, ignorava `PAUSED` e convertia `ERROR` em `DEGRADED`, embora o Rust já aceitasse os oito estados e tivesse tratamento específico para `ERROR`.
* **Telemetria defasada (item 7):** o diagnóstico da 0.8.2 confirmava que o envelope era válido e o parse funcionava, mas não identificava em qual etapa (hardware → engine → WebSocket → bridge Rust → eventos Tauri → Zustand → hook) a informação deixava de avançar.
* **Autorização (item 8):** `validate_source` fazia duas consultas separadas (`get_selected` e `selection_generation`) — uma nova seleção entre elas produzia um snapshot potencialmente inconsistente.
* **Retomada (item 9):** o `resume` verificava a pressão crítica antes de liberar o bloqueio para revalidar a origem, mas não revalidava todas as suspensões ao retomá-lo.
* **Orçamentos (item 10):** o teto global de 256 MiB era o único limite efetivo; a concessão do engine ao `visual_capture` era registrada, mas não determinava as alocações — e o frontend informava VRAM zero (não medida) e não repassava `vram_estimated` nem `session_generation` ao registro.
* **Métricas (item 13):** `note_preview_presented` recebia só a sequência e não a usava para validar a confirmação — uma confirmação repetida ou atrasada podia afetar os contadores.

## Principais Melhorias e Correções

### 1. Modo degradado realmente conservador (item 5, crítico)

* Sem telemetria, a configuração efetiva é reduzida de fato: até **10 FPS**, resolução processada até **416×416**, até **2 buffers** (`DEGRADED_MAX_FPS`, `DEGRADED_MAX_DIMENSION`, `DEGRADED_MAX_BUFFERS` em `frame_scheduler.rs`); perfis High/Extreme ficam temporariamente limitados.
* Pressão crítica previamente confirmada continua bloqueando até recuperação confiável; a recuperação é gradual após telemetria válida.

### 2. Estados operacionais preservados (item 6)

* `useCaptureResourceSync` aplica o estado operacional real 1:1 — `INITIALIZING` não vira `NORMAL`, `PAUSED` é aplicado (não ignorado) e `ERROR` não vira `DEGRADED` (o Rust impede captura insegura sob `ERROR`).
* Chamadas IPC serializadas na ordem de emissão, último estado aplicado só atualizado após sucesso confirmado, e novas tentativas controladas (backoff, no máximo 3) quando a sincronização falha.

### 3. Investigação da telemetria defasada (item 7)

* Diagnóstico por etapas com a infraestrutura existente (sem novo WebSocket): última amostra de hardware, última avaliação do engine, último pacote publicado/recebido, último evento Tauri, última atualização Zustand, ID da sessão do backend, sequência da avaliação e idade dos dados — expostos no painel de diagnóstico.
* Recuperação automática da telemetria: enquanto defasada, o hook re-solicita o status em intervalo fixo, independente da página aberta (o hook é montado no AppShell).

### 4. Autorização atômica (item 8, crítico)

* `WindowManager.selected_source_snapshot()` devolve um snapshot consistente da origem autorizada (identidade, geração da seleção, estado, geometria, revisão e dados nativos); `validate_source`/`revalidate_source` passam a validar a partir do snapshot (`AuthorizedSource::from_snapshot`, `snapshot_matches`).
* Revogação interna associada às mudanças de seleção: a entrega de quadros é impedida assim que a autorização deixa de ser válida, sem depender só do próximo `tick`.

### 5. Retomada manual sem concorrência residual (item 9)

* O `resume` centraliza a autorização das transições para `CAPTURING` e revalida **todos** os motivos de suspensão antes de aplicar o estado — pressão crítica surgida durante a revalidação impede a retomada.

### 6. Orçamentos de RAM e VRAM aplicados de fato (item 10)

* Rust: `ResourceBudget { ram_bytes, vram_bytes }` (`None` = concessão desconhecida, nunca zero) e `set_granted_budget`/`check_budget` — a admissão valida o custo estimado da sessão contra o orçamento concedido; se a sessão ativa passar a excedê-lo, tenta a configuração reduzida e, se nem ela couber, suspende com `BudgetExceeded`. Novo comando `capture_set_resource_budget(ram_bytes, vram_bytes)`.
* Frontend (lacuna de integração completada nesta etapa): a concessão é lida da entrada do consumidor `visual_capture` devolvida pelo próprio `POST /consumers/visual_capture/state` (a resposta já é a entrada do registro, com `granted_ram_mb`/`granted_vram_mb` — nenhuma nova chamada nem polling) e aplicada via `capture_set_resource_budget` quando a concessão é observável (estado `ACTIVE` ou `SUSPENDED`, geração conferida) e muda; sem concessão observável (`INITIALIZING`/`INACTIVE`/`ENDED` devolvem 0 por construção) nada é chamado — zero é limite real, não desconhecido.
* O frontend agora repassa `vram_estimated: true` e `session_generation` ao registro (`resourcesApi.reportVisualCaptureState`): a VRAM enviada é a estimativa fundamentada de `estimateCaptureVramMb` (superfícies × resolução), marcada como estimativa em vez de zero.

### 7. Redimensionamento baseado no provedor (item 11)

* `ContentSize` divergente é diferenciado de quadro inválido: dispara reconfiguração segura (validação de dimensões e custo da nova configuração, `RECONFIGURING`, invalidação dos buffers anteriores, recriação do frame pool, nova geração gráfica), com o custo total verificado antes de recriar as superfícies.

### 8. Encerramento do Capture Manager (item 12)

* Estados de encerramento explícitos (`RUNNING`, `STOP_REQUESTED`, `STOPPING`, `STOPPED`, `STOP_TIMEOUT`, `STOP_FAILED`): o handle da thread de fundo nunca é descartado por timeout — o encerramento continua acompanhado até a finalização. Falhas persistentes do `TryGetNextFrame` geram diagnóstico e recuperação limitada, em vez de serem tratadas como ausência temporária de quadro.

### 9. Métricas da captura (item 13)

* `note_preview_presented` agora é identificado por sessão, gerações e sequência (`PreviewConfirmation { session_id, session_generation, config_generation, sequence }`): só conta quadros efetivamente servidos na sessão ativa e ainda não contabilizados — confirmação repetida, de sessão anterior, de geração anterior ou de quadro nunca servido é descartada.
* Frontend (lacuna de integração completada nesta etapa): `CapturePreview` passa a identidade completa do quadro (vinda do cabeçalho binário da prévia) ao chamar o comando. O comando Rust mantém compatibilidade com chamada parcial (os três campos de identidade são opcionais).

### 10. Versão padronizada (0.8.3)

* App: `src-tauri/Cargo.toml`, `tauri.conf.json`, `Cargo.lock` (só a entrada do pacote `nexa-ai-player`), rodapé (`app-shell.tsx` v0.8.3), `appVersion` do relatório de diagnóstico.
* Contrato de captura: `CAPTURE_CONTRACT_VERSION` 0.8.3 (Rust e frontend) — o `CaptureStatus` não mudou de forma, mas o contrato da fase é 0.8.3.
* **Não mudou:** o protocolo Python↔Rust continua `0.8.1` (`protocol_version` em `config.py`, `EXPECTED_PROTOCOL_VERSION` e `EXPECTED_BACKEND_VERSION` no Rust, `CONTRACT_VERSION`/`expectedVersion` no `backendBridge.ts`, `contract_version` em `schemas/resources.py`, fallback da página de monitoramento) — nenhum envelope mudou. O backend Python continua se identificando como 0.8.1 e o Rust valida essa versão literalmente na conexão (`validate_backend_version`); subir só um dos lados quebraria a conexão — por isso a versão do backend não acompanha a versão do app, como já ocorria na 0.8.2.

## Testes

* **Frontend — 192 testes passando (vitest)**: eram 162; +30 novos (identidade completa da confirmação de prévia, orçamento concedido aplicado/não aplicado, `vram_estimated`/`session_generation` no registro, estados operacionais 1:1, recuperação de telemetria, entre outros).
* **Python — 80 testes passando**: eram 73; +7 novos (concessão e descarte de transição atrasada do consumidor `visual_capture`).
* **TypeScript — `tsc --noEmit` limpo; eslint limpo nos arquivos alterados** (o `eslint src` completo aponta 176 erros de formatação prettier pré-existentes — mesmo número da 0.8.2 — em arquivos não tocados por esta etapa; não introduzidos aqui).
* **`bun run desktop:frontend` com build OK (1,98 s).**
* **Rust — 31 testes novos escritos** (modo degradado conservador, autorização atômica, retomada, orçamentos, redimensionamento, encerramento, confirmação de prévia) — **não executados aqui** (sem `cargo` nesta VM; rodar `cargo test` no Windows antes do release). Não considerar aprovados antes da execução.

---

## Verificação de Integridade (PowerShell)

**Pendente** — sem artefato nesta etapa (build Tauri Windows não executado aqui). Após o build, preencher:

```powershell
(Get-FileHash "Nexa AI Player_0.8.3_x64-setup.exe" -Algorithm SHA256).Hash -eq "<SHA-256 do build>"
```

## Medições

Ver `docs/relatorio-fase-08.md` (adendo da v0.8.3) — diagnóstico completo, o que mudou por arquivo, resultados reais desta etapa (vitest, tsc, eslint, pytest, build do frontend desktop) e os cenários de benchmark do item 14 registrados como **pendentes** (Nexa aberto com captura inativa 5 min; Minimal 5 min; Low 10 min; Balanced 10 min; High 5 min; Extreme 5 min se sustentável; estabilidade em Balanced 30 min; captura encerrada 5 min; janela de teste própria com conteúdo conhecido e movimento contínuo; metas: inicialização < 2 s, Low 15 FPS, Balanced 30 FPS se sustentável, Extreme 60 FPS experimentais, latência < 20 ms, CPU adicional em Low < 5 p.p., RAM adicional em Low < 50 MB, até 3 buffers, estabilidade 30 min, zero sessões abandonadas/processos/WebSockets adicionais). As medições só podem ser feitas no Windows do Miguel (hardware i7-11800H / GTX 1650 / 8 GB RAM) — **nenhum número foi inventado**. Não é necessário atingir 60 FPS a qualquer custo; a estabilidade de Low e Balanced é mais importante.

## Pendências conhecidas (não bloqueiam o uso)

* **`cargo test` (incluindo os 31 testes Rust novos), `cargo check --locked`, build Tauri Windows/NSIS + SHA-256, testes de integração no Windows e medições reais de desempenho** — pendentes da homologação do Miguel; nenhum número inventado.
* **Causa da telemetria defasada no Windows do Miguel ainda não determinada a partir daqui** — o diagnóstico por etapas (item 7) foi instrumentado para identificar em qual etapa a informação deixa de avançar; a investigação precisa dos dados do runtime dele.
* Se o backend reiniciar com o WebSocket fora do ar, o `resourcesStatus` antigo permanece visível até a próxima carga ou pacote — o hook reporta indisponível (degradado, não bloqueado) até lá.
* O checklist de homologação está em `docs/windows.md`.
