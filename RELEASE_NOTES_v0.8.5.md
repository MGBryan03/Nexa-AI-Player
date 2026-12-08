# Nexa AI Player — Release Notes v0.8.5

**Data:** 2026-12-08
**Plataforma:** Windows x64 (NSIS Setup)
**Artefato:** `Nexa AI Player_0.8.5_x64-setup.exe` — **gerado** (3.918.615 bytes, 3,74 MiB)
**SHA-256:** **a recalcular sobre o instalador real — pendente**

> **Nota:** o build Tauri (alvo Windows NSIS) não foi executado na etapa de implementação — o ambiente de implementação é Linux e não possui `cargo`/toolchain Rust nem alvo Windows. O build foi executado depois pelo Miguel no Windows, na homologação (commit `8975cc7`): o instalador **foi gerado** (3.918.615 bytes, 3,74 MiB). O SHA-256 registrado no adendo de homologação continha um caractere NUL no início do hash e não pode ser confiado: o valor foi removido, **não** foi reconstruído por suposição, e está pendente de recálculo sobre o instalador real (ver seção "Homologação Física no Windows — v0.8.5" e o comando de recálculo). Nada aqui foi inventado: sem recálculo, não há hash verificado.

---

## O problema (Fase 08.5 — hotfix de segurança operacional e homologação definitiva)

A v0.8.4 deixou as garantias operacionais efetivas na prática e foi homologada no Windows pelo Miguel (commit `e8cdc3d`: `cargo test` 251/251, `cargo check --locked` OK, build Tauri com instalador NSIS de 3,73 MiB e benchmark real WGC/D3D11 — ver seção 18.12 do relatório), fechando a Fase 08. Mas a auditoria da Fase 08.5 encontrou riscos residuais: o novo consumidor de quadros do Vision Manager não utilizava a mesma verificação de revogação da autorização que a prévia visual — um resultado cuja análise começou com quadro autorizado ainda podia ser publicado depois da revogação; o `backend_session_id` não participava da validação das concessões, de modo que um reinício do backend (revisão recomeçando do 1) descartaria a concessão nova; `set_granted_budget` devolvia sucesso mesmo ao descartar uma concessão antiga; a negociação pré-sessão usava concessões sem identidade de sessão; a estimativa de RAM ignorava o vetor de pixels nativos que o WGC copia para a CPU; não havia separação entre geração nativa e geração processada; o encerramento podia registrar como limpo um timeout persistente; e o benchmark tinha o caminho de saída frágil e as ressalvas de medição não documentadas no artefato. Além disso, o relatório técnico continha 4 caracteres NUL.

## Diagnóstico

* **Publicação visual sem revalidação (item 5, crítico):** `publish_result` só verificava se a sessão do Vision Manager continuava ativa; `get_latest_detections` devolvia o cache sem consultar a validade da origem. Revogação entre a obtenção do quadro e a publicação não impedia o resultado.
* **Identidade das concessões (item 6, crítico):** `check_grant_identity` comparava principalmente sessão de captura, geração e revisão — sem `backend_session_id`, a sequência nova de um backend reiniciado (Backend B, revisão 1) era descartada como antiga diante da última aplicada (Backend A, revisão 25). E `set_granted_budget` retornava sucesso ao descartar, o que o frontend lia como aplicação confirmada.
* **Negociação pré-sessão (item 7):** as concessões do período anterior à inicialização não tinham vinculação forte com a tentativa específica; e o frontend podia substituir a configuração solicitada pela degradada durante a negociação, dificultando a recuperação do perfil original quando o orçamento voltava a permitir.
* **Estimativa de memória (item 8):** a RAM contabilizava buffers processados e prévia, mas não o vetor de pixels nativos (7,91 MiB no exemplo do PDF) nem picos transitórios de transferência/redimensionamento; e não estava documentado o que é liberado ou mantido quando o orçamento cai abaixo das superfícies já alocadas.
* **Gerações dos quadros (item 9):** `config_generation` acompanhava o frame pool; uma mudança só na resolução de saída não invalidava operações assíncronas com cópia do quadro anterior. O `authorization_check` usava o snapshot interno, sem nova consulta nativa ao Windows.
* **Encerramento (item 10):** segunda tentativa com STOP_TIMEOUT ainda seguia encerrando os demais serviços sem distinguir o resultado — sem registro de encerramento forçado.
* **Benchmark (item 11):** caminho de escrita dependente do CWD com falha silenciosa (`let _ =`); CPU/RAM/FPS/VRAM medidos com ressalvas não registradas no JSON; distinção entre benchmark nativo e integrado ausente do artefato.

## Principais Melhorias e Correções

### 1. Autorização na publicação dos resultados visuais (item 5, crítico)

* Novo `origin_still_authorized()` (falha fechada) em `vision_manager.rs`: exige sessão de captura viva com o mesmo ID, mesma geração de sessão, estado `Capturing`, portão central ainda entregando quadros, mesma geração processada e sequência válida. Pausa/suspensão também bloqueia a publicação.
* `publish_result()` revalida a origem antes de publicar; se falhar, descarta o resultado, **invalida o cache** e não emite nada. `get_latest_detections()` revalida antes de devolver a cópia; origem revogada → resultado removido do cache (definitivo), retorno `None`.

### 2. Identidade das concessões (item 6, crítico)

* `check_grant_identity` valida o `backend_session_id`: instância nova → valida e reinicia a ordenação; mesma instância → ordenação por revisão; instância já vista mas não atual → descarte. O conjunto `seen_backend_session_ids` impede flip-flop A→B→A.
* `set_granted_budget` devolve **`GrantOutcome` explícito** (`applied` / `discarded` / `rejected`, com `status` e `reason`): descarte e rejeição nunca mais parecem sucesso. O comando IPC `capture_set_resource_budget` aceita `admission_id` e devolve o `GrantOutcome`.
* Frontend: só `applied` registra a concessão; `discarded`/`rejected` retornam `false` sem novas tentativas. **Correção de um bug real encontrado na integração:** o comando Rust da v0.8.4 devolvia `Ack { ok: true }`, não `CaptureStatus` — o código antigo validava o Ack como `CaptureStatus`, falhava, repetia 3× e recusava o início. O novo parser corrige isso.

### 3. Negociação pré-sessão com Admission ID (item 7)

* Fluxo: solicitação autorizada → Admission ID → negociação → concessão vinculada à tentativa → sessão criada (transferir reserva) / início cancelado (invalidar reserva). O frontend gera o ID (`crypto.randomUUID`); o Rust o aceita e também gera ids para o fluxo conduzido por ele e para os testes (`request_admission`, `cancel_admission`, `start_with_admission`).
* **Solicitada × efetiva:** `configRequested` preserva o perfil escolhido; `configEffective` carrega a admitida. `tryRestoreRequestedConfig()` restaura o perfil original quando o orçamento volta a permitir, sem o usuário reselecionar.

### 4. Estimativa completa de memória (item 8)

* `estimate_session_cost` inclui o **vetor de pixels nativos na CPU** na RAM e o pico transitório (`TRANSIENT_PEAK_NATIVE_FRAMES = 1`, margem explícita de política, documentada como não-medição); `check_budget` compara pelo pico. O exemplo do PDF confere exatamente: 1920×1080, 640×360, 3 buffers → RAM 11,43 MiB, total 35,16 MiB.
* Política de suspensão documentada: liberados os buffers processados excedentes e a prévia; mantidos o handle gráfico (frame pool + staging) com a reserva registrada; superfícies nativas só liberadas no encerramento.

### 5. Gerações dos quadros (item 9)

* `config_generation` = **nativa** (frame pool); nova `processed_generation` = **pipeline de processamento** (resolução de saída). Mudança só na resolução invalida a geração processada anterior sem recriar o pool. Prévia e `note_preview_presented` usam a geração processada; novo `latest_processed_frame_for_consumer() -> (nativa, processada, quadro)`.
* **Visão ligada à geração processada:** o `tick()` do Vision Manager obtém o quadro processado e `origin_still_authorized` compara a geração processada viva — mudança só na resolução também invalida resultados pendentes.
* Revalidação nativa da origem antes de criar a sessão gráfica (`revalidate_selected_native()` + `revalidate_source_native()`): HWND reutilizado, PID/horário de criação divergente ou janela encerrada → captura rejeitada.

### 6. Encerramento controlado (item 10)

* Novo `AppShutdownOutcome` (`Clean` | `ForcedCaptureTimeout` | `CaptureFailed`) e classificador puro: **só `Stopped` é limpo**. Segunda tentativa STOP_TIMEOUT → encerramento forçado registrado explicitamente, handle/diagnóstico mantidos, fluxo controlado para os demais serviços. Novo comando `app_shutdown_outcome` (diagnóstico). Nenhuma terceira tentativa, nenhuma espera nova.

### 7. Benchmark nativo (item 11)

* Caminho de saída por `CARGO_MANIFEST_DIR` com falha alta se não salvar (antes: relativo ao CWD com falha silenciosa). JSON com `benchmark_kind: "native"`, `vram_measured: false`, `vram_mb: null` e `measurement_notes` com as 8 ressalvas + distinção nativo vs integrado. `#[ignore]` preservado; rápido 43 s, completo 75 min.
* `docs/benchmark-fase-08-windows.json` (artefato real do Miguel) **preservado intacto**.

### 8. Documentação (item 14)

* Removidos os **4 caracteres NUL** do relatório técnico (todos no trecho "desabilitado ([NUL] consumidores experimentais ativos)" — substituídos por `0`, preservando UTF-8). Resumo consolidado atualizado para v0.8.5, com o estado correto da homologação da v0.8.4 (seção 18.12), e adendo completo da 08.5 (seção 19), diferenciando testes simulados, testes nativos, benchmark isolado e homologação integrada.

### 9. Versão padronizada (0.8.5)

* App: `src-tauri/Cargo.toml`, `tauri.conf.json`, `Cargo.lock` (só a entrada do pacote `nexa-ai-player`), rodapé (`app-shell.tsx` v0.8.5), `appVersion` do relatório de diagnóstico.
* Contrato de captura: `CAPTURE_CONTRACT_VERSION` 0.8.5 (Rust e frontend).
* **Não mudou:** o protocolo Python↔Rust continua `0.8.1` (`protocol_version` em `config.py`, `EXPECTED_PROTOCOL_VERSION` e `EXPECTED_BACKEND_VERSION` no Rust, `CONTRACT_VERSION`/`expectedVersion` no `backendBridge.ts`, `contract_version` em `schemas/resources.py`, fallback da página de monitoramento) — nenhum envelope mudou. O backend Python continua se identificando como 0.8.1 e o Rust valida essa versão literalmente na conexão (`validate_backend_version`); subir só um dos lados quebraria a conexão — por isso a versão do backend não acompanha a versão do app, como já ocorria na 0.8.2/0.8.3/0.8.4.

## Testes

* **Frontend — 258 testes passando (vitest)**: eram 244; +14 novos (identidade de concessão, Admission ID, perfil solicitado preservado, resultado explícito de orçamento, entre outros).
* **Python — 87 testes passando**: nenhum Python tocado nesta fase.
* **TypeScript — `tsc --noEmit` limpo, 0 erros**; **eslint limpo** nos arquivos TS/TSX tocados.
* **`bun run desktop:frontend` com build OK (4,18 s).**
* **Rust — 24 testes novos escritos** (17 do núcleo de captura + 7 de visão/encerramento/benchmark) — **não executados aqui** (sem `cargo` nesta VM; rodar `cargo test` no Windows antes do release). Não considerar aprovados antes da execução.

---

## Verificação de Integridade (PowerShell)

**Instalador gerado; hash pendente de recálculo** — o instalador `Nexa AI Player_0.8.5_x64-setup.exe` (3.918.615 bytes, 3,74 MiB) foi gerado pelo Miguel no Windows (homologação, commit `8975cc7`). O SHA-256 registrado no adendo de homologação continha um caractere NUL no início e foi removido sem reconstrução por suposição. Recalcular sobre o instalador real, no Windows do Miguel:

```powershell
Get-FileHash "Nexa AI Player_0.8.5_x64-setup.exe" -Algorithm SHA256
```

Após o recálculo, registrar o hash aqui e na seção "Homologação Física no Windows — v0.8.5" de `docs/relatorio-fase-08.md`.

## Medições

Ver `docs/relatorio-fase-08.md` (adendo da v0.8.5 e seção "Homologação Física no Windows — v0.8.5") — diagnóstico completo, o que mudou por arquivo, resultados reais desta etapa (vitest, tsc, eslint, pytest, build do frontend desktop) e a homologação executada pelo Miguel no Windows (commit `8975cc7`): `cargo test` 275/275, vitest 258/258, pytest 87/87, `tsc --noEmit` 0 erros; benchmark rápido WGC/D3D11 — inicialização 199,17 ms; Minimal 10,15 FPS recebidos (10,01 processados); Low 15,1 FPS recebidos (15,01 processados); Balanced 24,12 FPS recebidos (24,17 processados); High 24,11 FPS recebidos (24,10 processados); Extreme 16,88 FPS; estabilidade Balanced 24,29 FPS — teto efetivo ~24 FPS em build debug. As medições reais da homologação da v0.8.4 (seção 18.12 do relatório) continuam válidas como referência: inicialização 211,92 ms; Minimal 10,0 FPS; Low 15,09 FPS com todas as metas batidas; Balanced 23,59 FPS; High 23,53 FPS; Extreme 16,44 FPS — teto efetivo ~23–24 FPS em build debug; zero sessões abandonadas; zero consumidores experimentais. **Nenhum número foi inventado.** O perfil Extreme permanece experimental; não é preciso atingir 60 FPS para aprovar a infraestrutura, desde que os limites efetivamente suportados sejam documentados.

## Pendências conhecidas (não bloqueiam o uso)

* **SHA-256 do instalador 0.8.5 a recalcular** — o instalador foi gerado (3.918.615 bytes, 3,74 MiB), mas o hash registrado continha um caractere NUL no início e foi removido sem reconstrução por suposição; recalcular com `Get-FileHash "Nexa AI Player_0.8.5_x64-setup.exe" -Algorithm SHA256` sobre o instalador real (ver "Verificação de Integridade"). A homologação da v0.8.5 foi concluída pelo Miguel (commit `8975cc7`): `cargo test` 275/275, `cargo check --locked` OK, build Tauri Windows/NSIS, testes de integração e benchmark rápido executados — ver seção "Homologação Física no Windows — v0.8.5". Restam pendentes (Fase 08.6, item 10): benchmark completo, benchmark integrado e comparação debug/release.
* **Causa da telemetria defasada no Windows do Miguel ainda não determinada a partir daqui** — o diagnóstico por etapas (item 7 da 08.3) continua instrumentado; a recuperação automática a cada 15 s existe, mas o problema não se considera resolvido só por ela.
* **Interpretação do item 8 a confirmar pelo Miguel:** a flag de informe de telemetria indisponível só muda após sucesso confirmado do IPC (ver seção 18.5 do relatório); se a intenção era marcar a política conservadora como confirmada mesmo com falha no IPC, ajustar na próxima fase.
* Se o backend reiniciar com o WebSocket fora do ar, o `resourcesStatus` antigo permanece visível até a próxima carga ou pacote — o hook reporta indisponível (degradado, não bloqueado) até lá.
* O checklist de homologação está em `docs/windows.md`.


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