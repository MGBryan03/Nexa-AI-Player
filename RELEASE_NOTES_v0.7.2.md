# Nexa AI Player — Release Notes v0.7.2

**Data:** 2026-12-08
**Plataforma:** Windows x64 (NSIS Setup)
**Artefato:** `Nexa AI Player_0.7.2_x64-setup.exe` — **pendente de build** (ver nota abaixo)
**SHA-256:** pendente de build (ver nota abaixo)

> **Nota:** o build Tauri (alvo Windows NSIS) não foi executado nesta etapa — o ambiente de implementação é Linux e não possui `cargo`/toolchain Rust nem alvo Windows. O artefato e o hash serão preenchidos após o build na máquina Windows. Nada aqui foi inventado: sem build, não há tamanho nem hash.

---

## Principais Melhorias e Correções

### 1. Consolidação definitiva da identidade, concorrência e acompanhamento nativo (Fase 07.2)

Correções incrementais e específicas sobre a Fase 07.1, sem criar novos módulos. A auditoria final encontrou uma falha particularmente importante na validação inicial da identidade da janela — corrigida aqui antes da captura visual da Fase 08. A Fase 08 continua travada até a aprovação desta consolidação.

* **Validação inicial da identidade (crítica)**: `select` agora constrói a identidade atual a partir da releitura nativa fresca (HWND, PID e horário de criação da leitura), com a geração do registro — só depois da validação bem-sucedida a identidade registrada é associada ao objeto atualizado. Antes, a identidade antiga era associada antes da comparação e o horário validado era o antigo, o que podia aceitar um processo recriado com mesmo HWND e PID.
* **Geração das identidades**: contador monotônico global de gerações no `WindowRegistry` — nunca reutilizado durante a sessão. Os tombstones continuam limitados a 64 entradas, mas a unicidade das novas identidades não depende mais só deles. Destruição de uma janela selecionada invalida sua autorização; janela recriada exige nova seleção.
* **Concorrência das descobertas**: validação da sequência e aplicação do resultado (inventário + monitores + revisão) agora ocorrem numa única operação atômica. Resultado obsoleto é descartado integralmente, inclusive os monitores. `MonitorManager` ganhou `read()` (só lê) e `apply()` (só aplica).
* **Geração da seleção**: nova geração específica da operação de seleção, independente da geração de identidade HWND. A releitura nativa da seleção valida novamente identidade e geração antes de atualizar o cache, emitir eventos, registrar transições ou marcar a janela como perdida — deseleção ou nova seleção durante a leitura descartam o resultado antigo.
* **Filtros e suspensão de descobertas**: `list_windows` respeita a suspensão como `refresh` já fazia (cache, sem enumeração). O evento global `InventoryChanged` carrega o snapshot canônico completo; só a resposta IPC carrega a projeção filtrada.
* **Encerramento dos hooks**: `stop()` agora tem join com limite e retém o handle para nova tentativa em caso de timeout (sem abandonar thread ativa); `UnhookWinEvent` é verificado em todos os caminhos de saída; falha de `PostThreadMessageW` gera diagnóstico específico; `start()` limpa recursos de inicializações anteriores. Novo diagnóstico `hook_shutdown_state` no status (`"idle"` | `"active"` | `"stopping"` | `"failed"`).
* **Máquina de estados**: classificação centralizada (`classify_operational_state`) — TRACKING só com identidade válida e geometria utilizável; janela visível com geometria indisponível recebe UNAVAILABLE; reconciliação sem alterações não emite eventos redundantes.

### 2. Segurança

* Atuação somente sobre janelas explicitamente selecionadas pelo usuário. Não implementado: captura de tela/gravação, envio de teclado/mouse, manipulação de processos externos, leitura de memória/injeção de DLL, contorno de proteções de captura, alteração forçada de foco/posição, automação de jogos. Títulos e caminhos de executáveis não são registrados desnecessariamente em logs persistentes.

### 3. Versão padronizada (0.7.2)

* Backend Python, Rust Bridge (`EXPECTED_BACKEND_VERSION` / `EXPECTED_PROTOCOL_VERSION`), `Cargo.toml`, `tauri.conf.json`, `backendBridge.ts`, `schemas/resources.py`, `config.py` e READMEs. `Cargo.lock` preservado (sem edição manual).

### 4. Testes

* **Frontend — 120 testes passando (vitest)**: correção de 2 testes do `useWindowStore` cuja fixture de status não tinha o campo novo `hook_shutdown_state`.
* **Python — 56 testes passando**: sem testes novos nesta fase (só padronização de versão).
* **Rust — 21 testes unitários novos escritos nos módulos `windows/`** (validação inicial com processo recriado, gerações monotônicas após 64+ remoções, descobertas concorrentes, geração da seleção, evento global não filtrado, consulta sob pressão crítica, join com limite, reclassificação de estado, geometria indisponível) — **não executados aqui** (sem `cargo` nesta VM; rodar `cargo test` no Windows antes do release — em especial os caminhos `cfg(windows)` do hook).

---

## Verificação de Integridade (PowerShell)

```powershell
# Preencher após o build Windows:
# (Get-FileHash "Nexa AI Player_0.7.2_x64-setup.exe" -Algorithm SHA256).Hash -eq "<SHA256>"
```

## Medições

Ver `docs/relatorio-fase-07.md` (seção 0.6, Fase 07.2) — o que foi feito por item do PDF, medições reais desta etapa (vitest, tsc, eslint, pytest) e itens marcados como pendentes de homologação nativa no Windows (cargo test, `cargo check --locked`, build Tauri, testes de integração e medições de desempenho).
