# Nexa AI Player — Release Notes v0.8.1

**Data:** 2026-12-08
**Plataforma:** Windows x64 (NSIS Setup)
**Artefato:** `Nexa AI Player_0.8.1_x64-setup.exe` — **pendente de build** (ver nota abaixo)
**SHA-256:** pendente de build (ver nota abaixo)

> **Nota:** o build Tauri (alvo Windows NSIS) não foi executado nesta etapa — o ambiente de implementação é Linux e não possui `cargo`/toolchain Rust nem alvo Windows. O artefato e o hash serão preenchidos após o build na máquina Windows. Nada aqui foi inventado: sem build, não há tamanho nem hash.

---

## Principais Melhorias e Correções

### 1. Prévia nítida e legível (pedido direto do Miguel)

A prévia da Central de captura estava borrada e com texto ilegível (print: janela WhatsApp 1920×1032, prévia 640×344, "Amostra atrasada").

* **Downscale por média de área**: cada pixel da prévia é a média de todos os pixels de origem do bloco — em vez da amostragem de um único pixel por posição, que borrava o texto e criava aliasing. O `row_pitch` real da origem é honrado na leitura.
* **Prévia maior**: de 320×180 para **640×360** (máx.), com proporção preservada.
* **Canvas em resolução nativa**: o quadro é desenhado pixel a pixel, sem upscale e sem suavização (`imageSmoothingEnabled = false`).
* **Transporte binário de verdade**: pixels como buffer binário (`[u32 LE tamanho-do-cabeçalho][cabeçalho JSON][pixels BGRA8]`), nunca como array JSON de números.
* **Quadros fora de ordem descartados**: sequência monotônica e geração de configuração validadas na store e no desenho; quadro atrasado de configuração anterior nunca é apresentado.
* **Rodapé corrigido**: exibia "v0.4.0 NATIVE" (fixo e desatualizado) — agora **v0.8.1**.

### 2. Segurança de memória das texturas (crítica, item 5)

* `read_frame_pixels` valida **tudo antes da cópia**: ContentSize contra a textura real, ponteiro mapeado não nulo, `row_pitch` compatível com o formato, tamanho da alocação dentro do orçamento e multiplicações com checagem de overflow. O parâmetro `_width` (antes ignorado) agora participa da validação.
* Formato DXGI verificado (`B8G8R8A8_UNORM`); `Unmap` garantido por guarda mesmo em erro.
* Dimensões incompatíveis → quadro descartado com segurança e reconfiguração solicitada.

### 3. Suspensão por pressão crítica (crítica, item 6)

* Motivos de suspensão separados (`ManualPause`, `WindowMinimized`, `WindowUnavailable`, `CriticalPressure`, `BackendUnavailable`, `AuthorizationRevoked`, `DeviceFailure`, `ReconfigureFailed`): uma sessão pode ter vários motivos simultâneos e só retoma quando **nenhum** resta e a revalidação passa.
* O `tick` não ressuscita mais a sessão suspensa por pressão crítica; início de novas capturas e retomada manual são bloqueados quando o orçamento não permite; pausa manual durante a recuperação é preservada.

### 4. Limite estrutural de FPS resolvido (alta, item 7)

* Recepção de quadros separada da manutenção: ciclo de recepção a cada **5 ms** e manutenção a cada **50 ms**. O teto de ~20 FPS do tick de 50 ms não existe mais — com relógio simulado e provedor mock, Balanced sustenta ~30 FPS e Extreme ~60 FPS.
* O scheduler não quantiza mais o ritmo (16,67 ms não vira 20 ms) e não faz rajada de recuperação após paradas.
* Não é um loop de CPU: cada iteração dorme 5 ms e o scheduler limita o trabalho ao ritmo do perfil.

### 5. Transporte realmente binário (alta, item 8)

* `capture_get_preview_frame` retorna `tauri::ipc::Response` binário; o cabeçalho JSON carrega sessão, **geração da sessão e geração da configuração** e as **métricas vivas** (FPS, descartes, latências, memória alocada).
* Dois comandos novos: `capture_note_preview_presented` (confirma apresentação, T4) e `capture_report_backend_unavailable` (política conservadora quando o backend some).

### 6. Redimensionamento, autorização e dispositivo (itens 9, 10, 15)

* **Geração de configuração**: reconfiguração invalida quadros antigos, recria o pool e confirma o sucesso; falha vai para estado seguro com nova tentativa em 1 s; redimensionamento durante a pausa reconfigura antes da retomada.
* **Autorização vinculada à seleção**: window_id, HWND, PID, geração da identidade e **geração da seleção** — remover e refazer a seleção na mesma janela invalida a autorização anterior. `mark_selected_lost` verifica a geração no caminho final.
* **Dispositivo gráfico**: dispositivo removido é erro controlado (não "ausência de quadro"); falhas de `Close` viram diagnóstico verificável; COM inicializado na thread de captura; WGC validado explicitamente; `shutdown` com join limitado a 5 s.

### 7. Integração com o Resource Management Engine (item 11)

* O consumidor `visual_capture` é registrado **INACTIVE** (0 MB) na inicialização — antes era ACTIVE/50 MB fixos mesmo sem sessão.
* Novo endpoint **`POST /api/v1/resources/consumers/visual_capture/state`**: o frontend informa o estado real da sessão (INACTIVE, INITIALIZING, ACTIVE, SUSPENDED, ENDED) ao registro, com RAM medida; o Rust aceita os estados INITIALIZING, PAUSED e ERROR do engine.
* Hook de sincronização **conservador**: sem telemetria, o backend é reportado como indisponível e nenhum NORMAL é inventado.

### 8. RAM/VRAM e métricas (itens 12, 13)

* Textura de staging **reutilizada**; teto de memória em **bytes** além da quantidade de posições; custo da sessão validado antes de criá-la (teto 256 MiB); sem clones desnecessários no caminho da prévia.
* Métricas com pontos T0–T4: `capture_latency_ms` é `None` quando não observável (nunca zero); contagens separadas de recebidos, processados, descartados e **apresentados**; `transfer_latency_ms` (GPU→CPU) medida.

### 9. Versão padronizada (0.8.1)

* Rust (`Cargo.toml`, `tauri.conf.json`, `Cargo.lock`, `backend_bridge.rs`), frontend (`captureContracts.ts`, `windowContracts.ts`, `backendBridge.ts`), Python (`config.py`, `schemas/resources.py`), docs e READMEs. Rodapé do app em 0.8.1.

### 10. Testes

* **Frontend — 157 testes passando (vitest)**: eram 144; +13 novos (prévia binária, store com gerações, contratos).
* **Python — 73 testes passando**: eram 59; +14 novos (registro do consumidor `visual_capture` e endpoint de estado).
* **TypeScript — `tsc --noEmit` limpo; eslint limpo; `bun run desktop:frontend` com build OK.**
* **Rust — 55+ testes unitários escritos nos módulos `capture/`/`windows` (Fases 08/08.1), incluindo os 14 novos do item 17** — **não executados aqui** (sem `cargo` nesta VM; rodar `cargo test` no Windows antes do release — em especial os caminhos `cfg(windows)` do WGC/D3D11). Não considerar aprovados antes da execução.

---

## Verificação de Integridade (PowerShell)

```powershell
# Preencher após o build Windows:
# (Get-FileHash "Nexa AI Player_0.8.1_x64-setup.exe" -Algorithm SHA256).Hash -eq "<SHA256>"
```

## Medições

Ver `docs/relatorio-fase-08.md` (adendo da Fase 08.1) — o que foi feito por item do PDF, medições reais desta etapa (vitest, tsc, eslint, pytest, build do frontend desktop) e itens marcados como pendentes de homologação nativa no Windows (`cargo test`, `cargo check --locked`, build Tauri, testes de integração e medições de desempenho — CPU, RAM, VRAM, latências, 30 min de estabilidade — sem números inventados).
