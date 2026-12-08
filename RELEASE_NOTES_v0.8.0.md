# Nexa AI Player — Release Notes v0.8.0

**Data:** 2026-12-08
**Plataforma:** Windows x64 (NSIS Setup)
**Artefato:** `Nexa AI Player_0.8.0_x64-setup.exe` — **pendente de build** (ver nota abaixo)
**SHA-256:** pendente de build (ver nota abaixo)

> **Nota:** o build Tauri (alvo Windows NSIS) não foi executado nesta etapa — o ambiente de implementação é Linux e não possui `cargo`/toolchain Rust nem alvo Windows. O artefato e o hash serão preenchidos após o build na máquina Windows. Nada aqui foi inventado: sem build, não há tamanho nem hash.

---

## Principais Melhorias e Correções

### 1. Motor de captura visual em tempo real (Fase 08)

Infraestrutura nativa de captura da janela explicitamente autorizada (Windows Graphics Capture / Direct3D 11), base para futuros módulos de pré-processamento, visão computacional e interpretação de ambientes.

* **Módulo Rust `src-tauri/src/capture/`** (13 arquivos): Capture Manager orquestrador, Capture Engine com provedores (WGC no Windows, mock para testes, sem suporte fora do Windows), validador de origem, sessão com máquina de estados (IDLE → VALIDATING → INITIALIZING → CAPTURING → PAUSED/SUSPENDED/RECONFIGURING → STOPPING → STOPPED/ERROR), frame buffer circular (padrão 3, máx. 8), scheduler por perfil, transporte binário de prévia e estatísticas com janelas temporais de 5 s.
* **Autorização explícita**: selecionar uma janela não inicia captura nenhuma — só o checkbox de autorização + "Iniciar captura" criam a sessão. A captura nunca migra silenciosamente para outra janela; minimizada suspende, encerrada encerra, identidade alterada invalida a autorização.
* **Contrato dos quadros**: metadados estruturados com row pitch real (nunca presumido como largura × 4), 4 timestamps distintos e sequence monotônica; quadros inválidos ou de sessão anterior são descartados e contados. Métricas indisponíveis são `None`/`null` — nunca zero como substituto.
* **12 comandos IPC** (`capture_get_capabilities`, `capture_start`, `capture_stop`, `capture_pause`, `capture_resume`, `capture_get_status`, `capture_get_statistics`, `capture_get_config`, `capture_update_config`, `capture_get_diagnostics`, `capture_get_preview_frame`, `capture_apply_resource_state`) e **6 eventos** `capture://*`. Prévia servida sob demanda (máx. 320×180, 10 FPS), sem Base64 e sem quadros por eventos JSON.
* **Perfis**: Minimal 10 FPS até 320×320, Low 15 até 416×416, Balanced 30 até 640×640, High 45 até 640×640, Extreme 60 até 960×960, Custom — sempre com proporção preservada.
* **Interface**: nova `CapturePage` (`/capture`) com abas Janela autorizada / Demonstração / Gravação local (Arena e gravação local preservadas), prévia em canvas, métricas reais, controles e diagnóstico. No navegador, informa explicitamente que a captura nativa está indisponível.
* **Recursos**: consumidor `visual_capture` (P2, 50 MB, ACTIVE) registrado no engine; sincronização do estado operacional no AppShell. Pausa manual nunca é anulada automaticamente pelo controlador de recursos.

### 2. Correções das ressalvas da Fase 07.2 (item 4 do PDF)

* **Concorrência da seleção (crítica)**: novo `selection_guard` no `WindowManager` — verificação final e aplicação da releitura nativa sob uma mesma proteção; revalidação do registro imediatamente antes de confirmar a seleção; snapshot e revisão lidos sob o mesmo bloqueio nos caminhos de cache.
* **Relatório da Fase 07**: caracteres corrompidos da seção de homologação corrigidos e codificação UTF-8 padronizada (zero ocorrências restantes de `?`); o histórico de homologação foi preservado.

### 3. Segurança

* Captura restrita à janela explicitamente autorizada, só para observação. Não implementado: captura oculta/sem autorização, gravação automática em disco, envio de imagens para servidores externos, contorno de proteções de conteúdo, captura automática de outras janelas, injeção de DLL/leitura de memória externa, envio automatizado de teclado/mouse, automação de jogos de terceiros. Quadros só em memória temporária, liberados ao fim da sessão.

### 4. Versão padronizada (0.8.0)

* Backend Python, Rust Bridge (`EXPECTED_BACKEND_VERSION` / `EXPECTED_PROTOCOL_VERSION`), `Cargo.toml`, `tauri.conf.json`, `backendBridge.ts`, `windowContracts.ts`, `schemas/resources.py`, `config.py` e READMEs. `Cargo.lock` com edição só na entrada do pacote `nexa-ai-player`.

### 5. Testes

* **Frontend — 144 testes passando (vitest)**: eram 120; +24 novos de captura (contratos Zod, serviço IPC, store).
* **Python — 59 testes passando**: eram 56; +3 novos (registro do consumidor `visual_capture` e `engine.start()` registrando-o).
* **TypeScript — `tsc --noEmit` limpo; eslint limpo; `bun run desktop:frontend` com build OK.**
* **Rust — 52 testes unitários novos escritos no módulo `capture/` + 3 novos em `window_manager.rs`** (correções 4.1–4.3 e todos os cenários obrigatórios do item 25, com provedor mock e janela de teste de conteúdo conhecido) — **não executados aqui** (sem `cargo` nesta VM; rodar `cargo test` no Windows antes do release — em especial os caminhos `cfg(windows)` do WGC/D3D11).

---

## Verificação de Integridade (PowerShell)

```powershell
# Preencher após o build Windows:
# (Get-FileHash "Nexa AI Player_0.8.0_x64-setup.exe" -Algorithm SHA256).Hash -eq "<SHA256>"
```

## Medições

Ver `docs/relatorio-fase-08.md` — o que foi feito por item do PDF, medições reais desta etapa (vitest, tsc, eslint, pytest, build do frontend desktop) e itens marcados como pendentes de homologação nativa no Windows (`cargo test`, `cargo check --locked`, build Tauri, testes de integração e medições de desempenho — CPU, RAM, latências, 30 min de estabilidade — sem números inventados).
