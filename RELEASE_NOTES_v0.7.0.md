# Nexa AI Player — Release Notes v0.7.0

**Data:** 2026-12-07
**Plataforma:** Windows x64 (NSIS Setup)
**Artefato:** `Nexa AI Player_0.7.0_x64-setup.exe` — **pendente de build** (ver nota abaixo)
**SHA-256:** pendente de build (ver nota abaixo)

> **Nota:** o build Tauri (alvo Windows NSIS) não foi executado nesta etapa — o ambiente de implementação é Linux e não possui `cargo`/toolchain Rust nem alvo Windows. O artefato e o hash serão preenchidos após o build na máquina Windows. Nada aqui foi inventado: sem build, não há tamanho nem hash.

---

## Principais Melhorias e Correções

### 1. Gerenciamento inteligente de janelas externas no Windows (Fase 07)
* **Rust proprietário das operações nativas**: novos módulos em `src-tauri/src/windows/` (tipos, erros, geometria, descoberta, validador, registro, monitores, tracker, eventos, gerenciador) com Win32/DWM/DPI. O Python não consulta o Windows.
* **Discovery**: enumeração de janelas de nível superior (EnumWindows, GetWindowTextW, GetClassNameW, GetWindowThreadProcessId, IsWindowVisible, IsIconic, GetWindowRect, GetClientRect, ClientToScreen, GetDpiForWindow, DwmGetWindowAttribute). Sem injeção de DLL, sem leitura de memória de processos externos.
* **Contrato por janela**: ID, HWND, PID, título, classe, processo, visibilidade, minimizada, maximizada, foco, cloaked, limites externos, área cliente, monitor, DPI, última atualização e disponibilidade. Título não é identidade — a identidade é (HWND, PID, início do processo, geração interna); HWND reutilizado invalida a seleção em vez de associá-la a outra janela.
* **Monitores e DPI**: resolução, coordenadas globais (negativas válidas), área útil, DPI, orientação e refresh quando disponíveis; escalas 100/125/150/175/200% sem aplicação dupla do fator.
* **Tracker**: eventos nativos prioritários (SetWinEventHook fora de contexto) + reconciliação centralizada leve (tick de 250 ms). Máquina de estados UNSELECTED, VALIDATING, TRACKING, MINIMIZED, HIDDEN, UNAVAILABLE, LOST, ERROR — cada transição com motivo, horário, identidade e revisão. Minimizada não é encerrada.
* **Integração com recursos**: intervalos de reconciliação por perfil (Minimal 5 s, Low 3 s, Balanced 2 s, High 1 s, Extreme 500 ms); em estado CRÍTICO a descoberta opcional é suspensa e só a validação essencial é preservada.

### 2. Comandos IPC e eventos tipados
* **Nove comandos** restritos à janela principal, sem comando genérico de API do Windows: `window_list`, `window_select`, `window_deselect`, `window_get_selected`, `window_refresh`, `window_get_geometry`, `window_get_monitors`, `window_get_status`, `window_get_diagnostics`.
* **Seis eventos** `windows://*` (`inventory-changed`, `selection-changed`, `geometry-changed`, `state-changed`, `monitor-changed`, `target-lost`), com agrupamento de movimento/redimensionamento (120 ms) e deduplicação.
* **Shutdown**: o `RunEvent::Exit` libera hooks nativos e tarefas do Window Manager antes de encerrar o backend.

### 3. Frontend — store, contratos e página
* **`useWindowStore` (Zustand, fonte única de verdade)**: inventário, seleção, geometria, monitores, revisão, disponibilidade, erros, estado do acompanhamento e histórico de até 200 transições. Assinatura única (`acquireWindowSubscription`) com contagem de assinantes; eventos/respostas com revisão antiga são descartados; sem polling; sem nova conexão WebSocket.
* **Contratos Zod** (`src/shared/windowContracts.ts`) espelhando os contratos Rust, com `contract_version` literal `0.7.0`. `windowService` valida todas as respostas e rejeita identificador vazio e filtro inválido antes de invocar o Rust; no navegador, lança `BackendUnavailableError` (sem fallback HTTP).
* **WindowsPage (`/windows`)**: inventário com filtros, painel da janela selecionada, diagnósticos (provedor, monitores, histórico de estados, erros recentes). No navegador, indica que as operações nativas estão indisponíveis. **Captura ainda não implementada** — explícito na página e no painel.

### 4. Segurança
* Atuação somente sobre janelas explicitamente selecionadas pelo usuário. Não implementado: captura de tela/gravação, envio de teclado/mouse, manipulação de processos externos, leitura de memória/injeção de DLL, contorno de proteções de captura, alteração forçada de foco/posição, automação de jogos. Títulos e caminhos de executáveis não são registrados desnecessariamente em logs persistentes.

### 5. Versão padronizada (0.7.0)
* Backend Python, Rust Bridge (`EXPECTED_BACKEND_VERSION` / `EXPECTED_PROTOCOL_VERSION`), `Cargo.toml`, `Cargo.lock` (pacote), `tauri.conf.json`, `backendBridge.ts`, `schemas/resources.py`, `config.py` e READMEs. Dependência `windows` 0.58 adicionada ao `Cargo.toml` (entradas no `Cargo.lock` geradas pelo `cargo` no primeiro build Windows).

### 6. Testes
* **Frontend — 116 testes passando (vitest)**: 16 novos da Fase 07 (contratos Zod, `windowService`, `useWindowStore` — incluindo prova de ausência de polling em 180 s de relógio simulado e descarte de revisão antiga).
* **Python — 52 testes passando**: sem alterações de comportamento, só literais de versão 0.7.0.
* **Rust — testes unitários escritos nos módulos `windows/`** (enumeração, títulos duplicados, HWND inválido/reutilizado, movimento, redimensionamento, minimização, restauração, encerramento, monitor secundário, coordenadas negativas, DPI, falha de API, eventos duplicados/agrupados, resposta antiga, IPC inválido, shutdown, pressão de recursos) — **não executados aqui** (sem `cargo` nesta VM; rodar `cargo test` no Windows antes do release).

---

## Verificação de Integridade (PowerShell)

```powershell
# Preencher após o build Windows:
# (Get-FileHash "Nexa AI Player_0.7.0_x64-setup.exe" -Algorithm SHA256).Hash -eq "<SHA256>"
```

## Medições

Ver `docs/relatorio-fase-07.md` — o que foi feito por item do PDF, medições reais desta etapa (vitest, tsc, eslint, pytest) e itens marcados como pendentes de homologação nativa no Windows (cargo test, build Tauri, testes de integração e medições de desempenho).
