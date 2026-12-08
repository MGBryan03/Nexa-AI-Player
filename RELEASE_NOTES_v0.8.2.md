# Nexa AI Player — Release Notes v0.8.2

**Data:** 2026-12-08
**Plataforma:** Windows x64 (NSIS Setup)
**Artefato:** `Nexa AI Player_0.8.2_x64-setup.exe` (3.65 MiB)
**SHA-256:** `2557FFAD52B09FA5FC13CCF81D65AF573593AB80954D1E949C2DA7B81E9FF0EE`

> **Nota (corrigida na Fase 08.3):** o build Tauri (alvo Windows NSIS) **foi executado** — pelo Miguel, na máquina Windows dele (commit `ebe6725`, "Captura visual"). O artefato e o hash abaixo são reais: instalador `Nexa AI Player_0.8.2_x64-setup.exe` (3,65 MiB), SHA-256 `2557FFAD52B09FA5FC13CCF81D65AF573593AB80954D1E949C2DA7B81E9FF0EE`, verificável com o comando de `Get-FileHash` da seção "Verificação de Integridade". A nota anterior ("o build não foi executado nesta etapa") estava desatualizada: o ambiente de implementação desta fase é Linux e não possui `cargo`/toolchain Rust nem alvo Windows, mas o build foi executado no Windows do Miguel e os valores foram preenchidos por ele. Ver `docs/relatorio-fase-08.md`, seção 16 (homologação Windows concluída).

---

## O problema (hotfix urgente)

Depois da v0.8.1, o Miguel abriu a Central de captura no Windows e encontrou o banner:

> `[IO] backend indisponível: novas capturas são bloqueadas até a reconexão.`

A prévia ficava em "Sem sessão" / IDLE ("Nenhuma captura em andamento") e o espelhamento não iniciava — mesmo com o topo da tela mostrando **"Backend Conectado 1028ms"** e "Captura nativa disponível".

## Diagnóstico (causa raiz)

A investigação encontrou uma cadeia de três falhas, nenhuma delas no backend Python em si:

1. **A Central de captura nunca carregava o status de recursos.** `refreshResources()` — a única carga HTTP de `resourcesStatus` — só era chamado pela `ResourcesPage`. Na Central de captura, `resourcesStatus` ficava `null` para sempre, e o hook `useCaptureResourceSync` interpretava `null` como "backend indisponível".
2. **"Backend Conectado" e "backend indisponível" medem coisas diferentes.** O cabeçalho mostra a latência do heartbeat HTTP (`httpLatencyMs`) — processo do backend no ar e HTTP respondendo. O bloqueio media a **telemetria de recursos** (pacotes WebSocket com `resources` + `isResourcesStale()`). No computador do Miguel a telemetria já chegava defasada desde a Fase 08 (o print anterior já mostrava "Amostra atrasada"); a política conservadora da 08.1 transformou essa condição pré-existente em bloqueio total da captura.
3. **Limiares não resolvem "sem telemetria".** O commit `3eaf027` do Miguel tentou corrigir aumentando os limiares de defasagem (multiplicador 2,5→6,0; `STALE_AFTER_MS` 7 s→15 s; Rust 6 s→15 s), mas limiares não ajudam quando não há pacote nenhum — ou quando o status nunca foi carregado. O mesmo commit introduziu o prefixo `[IO]` no banner (a formatação `[código] mensagem` em `extractErrorMessage`; o Rust mapeia `ResourceExhausted` para `NativeError::io`, código `IO`) e quebrou o `tsc --noEmit` (acesso por ponto em `Record<string, unknown>`).

**Verificado nesta etapa:** um envelope de telemetria real, gerado pelos modelos Pydantic reais do backend (`SystemMetricsResponse`, `HardwareMetricsResponse`, `ResourceStreamSummary` com orçamento e agendador), faz parse corretamente no `TelemetryPacketSchema` do frontend — o contrato do pacote está íntegro; a falha está a montante (telemetria sem chegar fresca / status nunca carregado). O envelope virou teste de regressão permanente (`src/shared/telemetryEnvelope.real.test.ts` + fixture).

## Principais Melhorias e Correções

### 1. Modo degradado: a falta de telemetria não bloqueia mais o espelhamento

* `CaptureManager::start()` **não rejeita mais** a captura quando só falta telemetria (`telemetry_unavailable`). O espelhamento é nativo (WGC) e funciona sem o backend Python.
* `report_backend_unavailable()` agora só registra o sinal e o expõe em `CaptureStatus.telemetry_unavailable` — **não suspende mais a sessão ativa** só por falta de telemetria.
* `resume()` também não é mais bloqueado por falta de telemetria.
* **O bloqueio continua valendo onde a segurança realmente exige:** pressão crítica confirmada (`resource_state.suspends_capture()` — CRITICAL/ERROR do Resource Engine) continua bloqueando novas capturas e suspendendo a ativa; autorização inválida continua bloqueando. A ausência de telemetria **nunca** é convertida em NORMAL — o estado real continua visível.
* Novo campo `telemetry_unavailable: bool` em `CaptureStatus` (Rust, contrato Zod e interface TypeScript).

### 2. A Central de captura agora carrega o status de recursos

* `useCaptureResourceSync` dispara `refreshResources()` quando o backend está conectado e `resourcesStatus` é `null` — uma única carga por sessão de backend, sem polling. Antes, só a página Recursos carregava esse dado.

### 3. Aviso honesto no lugar do banner de bloqueio

* A `CapturePage` mostra um aviso âmbar quando `status.telemetry_unavailable`: "Telemetria de recursos indisponível — a captura continua em modo degradado, sem monitoramento de pressão de recursos." O usuário vê o estado real e o espelhamento funciona.

### 4. Frescor da telemetria sem números inventados

* `useBackendStore.isResourcesStale()`: status de recursos **sem carimbo de tempo** agora é tratado como defasado (antes retornava "fresco" sem nenhuma evidência — o status podia ser de uma sessão anterior ao reinício do backend).
* Removidos os três `lastResourceTelemetryAt: Date.now()` introduzidos no commit `3eaf027` (estado inicial, `bumpHardwareSessionGeneration` e o `catch` de `refreshResources`): uma falha de refresh fingia telemetria fresca por 15 s. O carimbo agora só vem de dados reais — sucesso do `refreshResources` ou pacote WebSocket recebido.

### 5. `tsc --noEmit` verde novamente (regressão do commit `3eaf027`)

* `normalizeTelemetryEnvelope` (`backendBridge.ts`) e `extractErrorMessage` (`useCaptureStore.ts`) usavam acesso por ponto em `Record<string, unknown>` (erro TS4111). Convertidos para acesso por colchetes; o `Record<string, any>` da normalização de métricas foi tipado explicitamente (`NestedMetrics`), o que também resolve o `no-explicit-any` do eslint.

### 6. Versão padronizada (0.8.2)

* App: `src-tauri/Cargo.toml`, `tauri.conf.json`, `Cargo.lock` (só a entrada do pacote), rodapé (`app-shell.tsx` v0.8.2), `appVersion` do relatório de diagnóstico.
* Contrato de captura: `CAPTURE_CONTRACT_VERSION` 0.8.2 (Rust e frontend) — o `CaptureStatus` ganhou um campo obrigatório.
* **Não mudou:** o protocolo Python↔Rust continua `0.8.1` (`protocol_version`, `EXPECTED_PROTOCOL_VERSION`, `CONTRACT_VERSION` do `backendBridge.ts`) — nenhum envelope mudou.

## Testes

* **Frontend — 162 testes passando (vitest)**: eram 157; +5 novos (hook `useCaptureResourceSync` — carga HTTP do status, aplicação do estado real, `isResourcesStale` sem carimbo — e parse do envelope real do backend Python).
* **Python — 73 testes passando**: sem mudança de comportamento no backend; a suíte agora também roda neste ambiente Linux (73/73).
* **TypeScript — `tsc --noEmit` limpo; eslint limpo nos arquivos alterados** (o `eslint src` completo aponta 176 erros de formatação prettier pré-existentes em 18 arquivos não tocados por esta etapa — não introduzidos aqui).
* **`bun run desktop:frontend` com build OK.**
* **Rust — testes executados no Windows do Miguel (homologação, ver `docs/relatorio-fase-08.md`, seção 16): `cargo test` 186 passed, 0 failed; `cargo check --locked` OK.** Antes desta correção, esta seção dizia que os testes Rust não haviam sido executados aqui (sem `cargo` nesta VM) — o que continua verdadeiro para o ambiente Linux de implementação, mas a homologação Windows os executou e aprovou.

---

## Verificação de Integridade (PowerShell)

```powershell
(Get-FileHash "Nexa AI Player_0.8.2_x64-setup.exe" -Algorithm SHA256).Hash -eq "2557FFAD52B09FA5FC13CCF81D65AF573593AB80954D1E949C2DA7B81E9FF0EE"
```

## Medições

Ver `docs/relatorio-fase-08.md` (adendo da v0.8.2) — diagnóstico completo, o que mudou por arquivo, resultados reais desta etapa (vitest, tsc, eslint, pytest, build do frontend desktop) e itens marcados como pendentes de homologação nativa no Windows (`cargo test`, `cargo check --locked`, build Tauri, testes de integração e medições de desempenho — sem números inventados).

## Pendências conhecidas (não bloqueiam o uso)

* **Por que a telemetria não chega fresca no Windows do Miguel ainda não foi determinado a partir daqui** — o envelope é válido e o parse funciona; a causa está no runtime (stream WebSocket, monitor de hardware ou sessão). A Central de Diagnóstico mostra o estado real (`telemetry_stale`, último pacote, logs do backend) para investigar lá. O modo degradado existe justamente para o espelhamento não depender dessa resposta.
* Se o backend reiniciar com o WebSocket fora do ar, o `resourcesStatus` antigo permanece visível até a próxima carga ou pacote — o hook reporta indisponível (degradado, não bloqueado) até lá.
