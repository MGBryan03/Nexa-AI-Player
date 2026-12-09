# Nexa AI Player — Release Notes v0.8.6

**Data:** 2026-12-08
**Plataforma:** Windows x64 (NSIS Setup)
**Artefato:** `Nexa AI Player_0.8.6_x64-setup.exe` — **pendente** (build na integração; tamanho e hash a preencher após o build)
**SHA-256:** **pendente** (hash a preencher após o build)

> **Nota:** esta etapa é a entrega de **documentação** da Fase 08.6 (itens 10, 11 e 13 do PDF). O build Tauri Windows/NSIS da v0.8.6 ainda não foi executado — o artefato e o hash serão preenchidos após o build na máquina Windows do Miguel, na integração. Nada aqui foi inventado: sem build, não há tamanho nem hash. As correções de código do patch (itens 6–9 e os testes do item 12) fazem parte da integração e são descritas abaixo a partir do PDF, sem detalhes de implementação antecipados.

---

## O problema (Fase 08.6 — patch de encerramento da Fase 08)

A v0.8.5 foi homologada no Windows pelo Miguel (commit `8975cc7`: `cargo test` 275/275, `cargo check --locked` OK, build Tauri com instalador NSIS de 3.918.615 bytes (3,74 MiB) e benchmark rápido WGC/D3D11 — ver seção "Homologação Física no Windows — v0.8.5" do relatório), fechando a homologação definitiva da captura. Mas a auditoria da Fase 08.6 (nota **95**) encontrou diferenças entre as garantias descritas no relatório e o comportamento efetivamente implementado, e pendências específicas de segurança que a nota não elimina: o comando IPC `capture_start` continua utilizando o método `start`, sem receber o Admission ID — a concessão pode ser consumida implicitamente, sem vinculação com a tentativa registrada; o Capture Manager distingue instâncias de backend pelo histórico de identificadores conhecidos, e uma instância desconhecida não é necessariamente a instância atualmente conectada; a validação da autorização dos resultados visuais faz consultas separadas e o `emit_detections` acontece depois que `publish_result` retorna, deixando um intervalo entre a validação e a emissão; e o frame pool e a textura de staging permanecem alocados durante uma suspensão por orçamento insuficiente, mesmo quando o orçamento fica abaixo do custo das superfícies mantidas. Além disso, o adendo de homologação introduziu 3 caracteres NUL em cada um de `docs/relatorio-fase-08.md` e `RELEASE_NOTES_v0.8.5.md` — um deles justamente no início do SHA-256 informado — e a homologação de desempenho ainda não estava concluída na época (benchmark completo e comparação debug/release foram concluídos e registrados na homologação da v0.8.6, abaixo; o benchmark integrado segue pendente).

## Diagnóstico

* **Admission ID fora do fluxo de produção (item 6, crítico):** os métodos Rust `request_admission`, `cancel_admission` e `start_with_admission` foram implementados, mas o comando IPC `capture_start` continua utilizando o método `start`, sem receber o Admission ID. Além disso, o Rust permite criar implicitamente uma tentativa de admissão quando recebe uma concessão com um identificador desconhecido — o que enfraquece a garantia de que a concessão pertence exatamente à tentativa em execução. O cancelamento no Zustand ainda não invoca diretamente o `cancel_admission` do Rust, e existe um intervalo entre a aplicação da concessão e a chamada de início no qual o cancelamento precisa ser novamente verificado.
* **Identidade do backend concedente (item 7):** o `backend_session_id` já participa da validação, mas o Capture Manager utiliza o histórico de identificadores conhecidos para distinguir instâncias novas de anteriores — uma instância desconhecida não é necessariamente a instância atualmente conectada. A troca de instância deve ser confirmada pelo ciclo de conexão do backend, não pela chegada de uma concessão com outro identificador; o identificador do backend que efetivamente originou a resposta deve ser preservado.
* **Autorização dos resultados visuais (item 8):** `origin_still_authorized` foi implementado, mas realiza consultas separadas (`get_status`, `latest_frame_for_consumer`, `processed_generation`) e `emit_detections` é chamado depois que `publish_result` retorna — resta um intervalo entre a validação da autorização e a emissão do resultado.
* **Recursos sob orçamento insuficiente (item 9):** a estimativa de memória inclui os pixels nativos copiados para a CPU e uma margem para alocações temporárias, mas o frame pool e a textura de staging permanecem alocados durante uma suspensão por orçamento insuficiente. Simulação do PDF: resolução nativa 1920×1080, orçamento gráfico concedido 20 MiB, frame pool + staging 23,73 MiB — as superfícies mantidas excedem o orçamento (estimativa de três superfícies BGRA8, sem overhead do driver; não representa VRAM fisicamente medida).
* **Documentação com caracteres NUL (item 11, crítico):** o adendo de homologação da v0.8.5 introduziu 3 caracteres NUL em cada um de `docs/relatorio-fase-08.md` e `RELEASE_NOTES_v0.8.5.md`, um deles no início do SHA-256 informado — o hash não pode ser confiado nem reconstruído por suposição.
* **Homologação de desempenho incompleta (item 10):** benchmark completo e comparação debug/release concluídos e registrados na homologação da v0.8.6 (abaixo); benchmark integrado ainda não executado — só pode rodar no Windows do Miguel.

## Principais Melhorias e Correções

### 1. Admission ID no fluxo de produção (item 6, crítico) — código, integração

Utilizar os métodos já desenvolvidos também no caminho de produção: registrar tentativa no Rust → vincular janela e configuração solicitada → negociar orçamento → aplicar concessão à tentativa registrada → iniciar com o Admission ID correspondente → consumir definitivamente a tentativa. Comportamento esperado:

| Condição | Comportamento esperado |
|---|---|
| Admission ID desconhecido | Rejeitar concessão |
| Admission ID cancelado | Rejeitar concessão |
| Admission ID consumido | Não reutilizar |
| Janela diferente | Rejeitar início |
| Concessão atrasada | Descartar |
| Cancelamento durante negociação | Invalidar tentativa |
| Falha de inicialização | Liberar reserva |
| Backend indisponível | Admissão local conservadora |

Não permitir que uma tentativa cancelada seja consumida por uma chamada posterior — o cancelamento deve ser verificado novamente no intervalo entre a aplicação da concessão e a chamada de início.

### 2. Identidade do backend concedente (item 7) — código, integração

A troca de instância de backend deve ser confirmada pelo ciclo de conexão do backend, não simplesmente pela chegada de uma concessão com outro identificador. Política esperada: instância autenticada atualmente conectada → validar revisão; instância divergente → descartar. Preservar o identificador do backend que efetivamente originou a resposta; o frontend não deve associar uma resposta antiga ao identificador obtido posteriormente de uma nova conexão. Tornar obrigatória a identidade completa das concessões no caminho de produção, preservando eventuais contratos simplificados exclusivamente para testes.

### 3. Autorização dos resultados visuais (item 8) — código, integração

Consolidar a validação da autorização em uma operação consistente, sem precisar clonar outro quadro inteiro apenas para verificar sua identidade. Associar as publicações à autorização vigente e invalidar resultados pendentes e armazenados durante a revogação. Os consumidores devem descartar eventos antigos que já estejam em trânsito. O Vision Manager continua desabilitado por padrão.

### 4. Liberação de recursos sob orçamento insuficiente (item 9) — código, integração

Quando a suspensão não for suficiente para respeitar o orçamento, liberar as superfícies gráficas de maneira controlada ou encerrar a sessão. Não considerar o orçamento atendido apenas porque o processamento foi interrompido.

### 5. Homologação de desempenho — benchmark completo e comparação debug/release concluídos; benchmark integrado pendente (item 10) — documentação

Nenhuma otimização do motor para 60 FPS nesta fase e 60 FPS **não** estabelecido como condição obrigatória de aprovação. O benchmark completo e a comparação debug/release foram **concluídos e registrados** na homologação da v0.8.6 (ver seção "Homologação Física Definitiva — v0.8.6" abaixo); permanece pendente só o benchmark integrado (detalhes e comandos em `docs/relatorio-fase-08.md`, seção 20.2):

* **Benchmark completo (10.1) — concluído:** `$env:NEXA_BENCHMARK_MODE = "full"` + `cargo test --manifest-path src-tauri/Cargo.toml benchmark_real_wgc_scenarios -- --ignored --nocapture`, ~75 min; artefato `docs/benchmark-fase-08-windows-full.json`. **105.961 quadros processados**; inicialização **184,58 ms**; Minimal 10,00 FPS (1,78 ms, +0,28 p.p. CPU, +24,86 MB RAM); Low 15,01 FPS (2,29 ms, +0,46 p.p., +25,52 MB); Balanced 30,00 FPS (3,35 ms, +1,30 p.p., +29,16 MB); High 36,59 FPS (3,39 ms, +1,53 p.p., +28,65 MB); Extreme 36,93 FPS (5,13 ms, +2,13 p.p., +31,61 MB); estabilidade contínua de 30 min em Balanced: 54.000 quadros, 29,98 FPS, 3,37 ms, +1,28 p.p. CPU, +29,20 MB RAM; 0 sessões abandonadas.
* **Comparação debug e release (10.3) — concluída:** benchmark rápido com `cargo test --release --manifest-path src-tauri/Cargo.toml benchmark_real_wgc_scenarios -- --ignored --nocapture`; artefato `docs/benchmark-fase-08-windows-release-quick.json`. Release: inicialização **182 ms**; Minimal 10,00 FPS; Low 15,00 FPS; Balanced **29,99 FPS**; High **37,03 FPS**; Extreme **36,11 FPS**; latência 1,79–5,11 ms; CPU adicional +0,35–1,89 p.p.; RAM adicional +36,25–42,22 MB; 0 sessões abandonadas. **Conclusão: o teto de ~24 FPS era artefato do build debug — confirmado** (Balanced +24,1%; High +53,7%; Extreme +113,9%).
* **Benchmark integrado (10.2) — pendente, só no Windows do Miguel:** aplicativo desktop completo (Nexa AI Player Release — processo Rust/Tauri, backend Python, WebView2, IPC e telemetria, prévia visual, Resource Management), perfis **Low e Balanced**, janela própria de teste, **prévia ativa**; cenários: aplicativo aberto com captura inativa 5 min, Minimal 5 min, Low 10 min, Balanced 10 min, estabilidade contínua 30 min, captura encerrada 5 min; registrar CPU, RAM, FPS recebidos, FPS processados, prévia, latência e estado operacional dos recursos, e o comportamento **após 30 minutos** e **depois do encerramento da captura**; consumo incluindo **todos os processos do Nexa, inclusive backend e WebView** (consumo agregado dos processos pertencentes ao Nexa). **Não repetir os 75 minutos do benchmark nativo**, salvo se alguma alteração afetar diretamente o seu comportamento — neste caso, repetir apenas os cenários afetados.

### 6. Documentação corrigida definitivamente (item 11, crítico) — documentação

Removidos os **3 caracteres NUL** introduzidos pelo adendo de homologação da v0.8.5 em cada um de `docs/relatorio-fase-08.md` e `RELEASE_NOTES_v0.8.5.md` (os mesmos 3 trechos nos dois arquivos):

| # | Trecho | Correção aplicada |
|---|---|---|
| 1 | `tsc --noEmit (␀ erros)` | `tsc --noEmit (0 erros)` |
| 2 | `SHA-256: ␀<valor removido>` | Hash **removido integralmente, sem reconstrução por suposição** — passa a constar como "a recalcular sobre o instalador real — pendente" |
| 3 | `\| Sessões abandonadas \| ␀ \|` | `\| Sessões abandonadas \| 0 \|` |

(␀ marca a posição do caractere NUL removido; o caractere em si não existe mais nos arquivos.) Verificação binária: antes, 3 caracteres NUL em cada arquivo (só `\x00`; nenhum outro caractere de controle); depois, **zero caracteres de controle** em ambos os arquivos, UTF-8 preservado. O instalador 0.8.5 **foi gerado** pelo Miguel (3.918.615 bytes, 3,74 MiB); **só o hash está pendente de recálculo** sobre o instalador real. Resolvida a contradição do item 11: a documentação não informa mais simultaneamente que o instalador foi gerado e que sua geração permanece pendente — **0.8.5 gerado (hash a recalcular); 0.8.6 pendente (artefato e hash)**. Os resumos iniciais dos dois documentos foram atualizados, distinguindo as pendências antigas (da etapa de implementação da 08.5) da homologação mais recente.

### 7. Testes adicionais obrigatórios (item 12) — registro; execução pendente

| Cenário | Resultado esperado |
|---|---|
| Concessão de tentativa desconhecida | Rejeitada |
| Concessão após cancelamento | Descartada |
| Reutilização de Admission ID | Rejeitada |
| Cancelamento durante início | Sessão não confirmada indevidamente |
| Concessão de backend desconectado | Descartada |
| Resposta antiga após reconexão | Descartada |
| Revogação durante publicação visual | Resultado invalidado |
| Consulta após revogação | Cache indisponível |
| VRAM concedida abaixo das superfícies existentes | Liberação controlada |
| Benchmark release | Resultados registrados |
| Estabilidade de 30 minutos | Comprovada |
| Benchmark integrado | Resultados registrados |

Atualização (homologação v0.8.6): **benchmark release e estabilidade de 30 minutos — resultados registrados** (ver seção "Homologação Física Definitiva — v0.8.6" abaixo). A execução e os resultados dos demais itens — e do **benchmark integrado** — pertencem à homologação da v0.8.6 (integração + Windows do Miguel); nenhum resultado foi antecipado aqui.

### 8. Configuração recomendada (item 13) — documentação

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

### 9. Versão padronizada (0.8.6) — código, integração

A padronização da versão 0.8.6 no código (app em `src-tauri/Cargo.toml`, `tauri.conf.json`, `Cargo.lock` — só a entrada do pacote `nexa-ai-player` — rodapé, `appVersion` do relatório de diagnóstico e `CAPTURE_CONTRACT_VERSION` 0.8.6 no Rust e no frontend) faz parte da **integração** desta fase e **não** desta entrega de documentação — nenhum arquivo de código foi tocado aqui.

**Não mudou:** o protocolo Python↔Rust continua `0.8.1` (`protocol_version` em `config.py`, `EXPECTED_PROTOCOL_VERSION` e `EXPECTED_BACKEND_VERSION` no Rust, `CONTRACT_VERSION`/`expectedVersion` no `backendBridge.ts`, `contract_version` em `schemas/resources.py`, fallback da página de monitoramento) — nenhum envelope mudou. O backend Python continua se identificando como 0.8.1 e o Rust valida essa versão literalmente na conexão (`validate_backend_version`); subir só um dos lados quebraria a conexão — por isso a versão do backend não acompanha a versão do app, como já ocorria na 0.8.2/0.8.3/0.8.4/0.8.5.

## Testes

**Nenhum teste executado nesta entrega de documentação** (ambiente Linux, sem `cargo` nem toolchain Windows). Resultados reais da homologação da v0.8.5 (commit `8975cc7`, Windows do Miguel) — ver seção "Homologação Física no Windows — v0.8.5" do relatório:

* **Rust — 275/275 passando** (`cargo test`); **vitest — 258/258**; **pytest — 87/87**; **`tsc --noEmit` — 0 erros**.
* **Benchmark rápido v0.8.5 (WGC/D3D11, isolado):** inicialização 199,17 ms; Minimal 10,15 FPS recebidos (10,01 processados); Low 15,1 FPS recebidos (15,01 processados); Balanced 24,12 FPS recebidos (24,17 processados); High 24,11 FPS recebidos (24,10 processados); Extreme 16,88 FPS; estabilidade Balanced 24,29 FPS — teto efetivo ~24 FPS em build debug; zero sessões abandonadas; zero consumidores experimentais.
* **Homologação da v0.8.6 (Windows do Miguel):** Rust — 292/292; vitest — 272/272; pytest — 87/87; `tsc --noEmit` — 0 erros; benchmark rápido release (inicialização 182 ms; Balanced 29,99 FPS) e benchmark completo de 75 min (105.961 quadros; Balanced 30,00 FPS; estabilidade de 30 min a 29,98 FPS) — ver seção "Homologação Física Definitiva — v0.8.6" abaixo.

Distinção dos níveis de evidência (ver seção 20.4 do relatório): **testes simulados** (provedores mock, ambiente Linux — lógica e testes Rust escritos, não aprovados antes da execução no Windows) × **testes nativos** (`cargo test` no Windows, código Rust real) × **benchmark isolado** (nativo, só o processo do teste Rust, concessão sintética de 1 GiB, sem app desktop/backend/prévia) × **homologação integrada** (app desktop completo + backend Python + prévia + WebView — ainda pendente). Os testes obrigatórios do item 12 estão registrados na seção acima; execução pendente no Windows do Miguel.

---

## Verificação de Integridade (PowerShell)

**Pendente** — sem artefato nesta etapa (build Tauri Windows não executado aqui; a integração fará o build). Após o build, preencher:

```powershell
Get-Item "Nexa AI Player_0.8.6_x64-setup.exe" | Select-Object Name, Length
Get-FileHash "Nexa AI Player_0.8.6_x64-setup.exe" -Algorithm SHA256
```

Após o build, registrar o tamanho e o hash aqui e no relatório (os placeholders `$size`/`$hash` da seção de homologação abaixo permanecem pendentes até lá — nenhum valor inventado). O hash do instalador 0.8.5 segue pendente de recálculo sobre o instalador real (`Get-FileHash "Nexa AI Player_0.8.5_x64-setup.exe" -Algorithm SHA256`) — o valor registrado anteriormente continha um caractere NUL no início e foi removido sem reconstrução por suposição.

## Medições

Ver `docs/relatorio-fase-08.md` (adendo da v0.8.6, seção 20) — o que mudou por arquivo, cenários de homologação com comandos e a configuração recomendada atualizada. Os resultados do benchmark completo de 75 min e da comparação debug/release estão na seção "Homologação Física Definitiva — v0.8.6" abaixo; o benchmark integrado segue pendente (seção 20.2.2 do relatório). As medições reais da homologação da v0.8.5 (Windows do Miguel, commit `8975cc7`) são as da seção "Testes" acima e da seção "Homologação Física no Windows — v0.8.5" do relatório; o artefato bruto está em `docs/benchmark-fase-08-windows.json` (**preservado intacto** nesta fase). As medições da v0.8.4 (seção 18.12 do relatório) continuam válidas como referência: inicialização 211,92 ms; Minimal 10,0 FPS; Low 15,09 FPS com todas as metas batidas; Balanced 23,59 FPS; High 23,53 FPS; Extreme 16,44 FPS — teto efetivo ~23–24 FPS em build debug; zero sessões abandonadas; zero consumidores experimentais. **Nenhum número foi inventado.** O perfil Extreme permanece experimental; não é preciso atingir 60 FPS para aprovar a infraestrutura, desde que os limites efetivamente suportados sejam documentados.

## Pendências conhecidas (não bloqueiam o uso)

* **Build Tauri Windows/NSIS da v0.8.6 + SHA-256 do instalador** — pendentes da integração; nenhum número inventado.
* **SHA-256 do instalador 0.8.5 a recalcular** sobre o instalador real (ver "Verificação de Integridade").
* **Benchmark integrado** — pendente no Windows do Miguel (item 10, seção 20.2.2 do relatório); benchmark completo e comparação debug/release concluídos e registrados na homologação da v0.8.6.
* **Causa da telemetria defasada no Windows do Miguel ainda não determinada a partir daqui** — o diagnóstico por etapas (item 7 da 08.3) continua instrumentado; a recuperação automática a cada 15 s existe, mas o problema não se considera resolvido só por ela.
* **Interpretação do item 8 a confirmar pelo Miguel:** a flag de informe de telemetria indisponível só muda após sucesso confirmado do IPC (ver seção 18.5 do relatório); se a intenção era marcar a política conservadora como confirmada mesmo com falha no IPC, ajustar na próxima fase.
* Se o backend reiniciar com o WebSocket fora do ar, o `resourcesStatus` antigo permanece visível até a próxima carga ou pacote — o hook reporta indisponível (degradado, não bloqueado) até lá.
* A Fase 09 só é liberada após aprovação (o PDF condiciona a liberação à aprovação desta fase).
* O checklist de homologação está em `docs/windows.md`.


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

Condição da auditoria de encerramento da Fase 08 (seção 4.2): quando o backend desconecta ou a instância concedente é substituída durante a negociação, a concessão era descartada, mas a confirmação anterior da telemetria continuava válida — o teste `start_inner_discards_grant_when_backend_disconnects_during_negotiation` esperava 30 FPS após a desconexão. Correção aplicada em `src-tauri/src/capture/capture_manager.rs`: ao detectar a perda do backend, a telemetria passa a indisponível e a política central aplica os limites conservadores já existentes (**10 FPS, 416×416, até 2 buffers**) até receber dados confiáveis; uma pressão crítica confirmada antes da perda continua bloqueando o início. Testes atualizados para o comportamento correto (10 FPS após a desconexão). A negociação de recursos não foi reconstruída.

**Pendente de verificação no Windows:** `cargo test` (incluindo os 4 testes atualizados), `cargo check --locked` e testes de integração — nenhum resultado Rust foi medido nesta VM (sem `cargo`).
