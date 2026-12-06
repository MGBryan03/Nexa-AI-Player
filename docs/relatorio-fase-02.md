# Relatório técnico — Nexa AI Player, Fase 02

## Classificação

**Implementação entregue; aguardando validação local Windows.** Não homologada. Nenhuma compilação/execução Tauri em Windows, instalador NSIS ou validação de DPI foi executada neste ambiente. Não foi iniciada a Fase 03.

## Preservação da base

Interface escura/ciano e as oito páginas mantidas. TanStack Start SSR da Lovable preservado. Nenhum componente operacional foi substituído por placeholder. Perfis, agentes em IDLE, emergência, metadados de modelos, cenários, vídeo local, logs e importação/exportação existentes continuam presentes. Os registros agora aguardam confirmação de gravação; no navegador continuam em localStorage, no Tauri usam arquivos próprios do aplicativo.

## Implementação desktop

- Tauri 2 / Rust com Cargo.toml, build.rs, comandos IPC, capabilities e permissões próprias. Sem Electron.
- Entrada estática em desktop/index.html e desktop/src-entry.tsx; Vite separado reutiliza a árvore TanStack existente. Shell raiz diferencia a entrada estática do documento SSR, evitando HTML aninhado.
- Dev: porta loopback 1420. Produção: dist-desktop embutido, não servidor SSR ou dist/client.
- Metadados v0.2.0, ícones próprios PNG/ICO, bundle NSIS para usuário atual. Janela 1440×900, mínimo 900×650, redimensionamento e barra Windows nativa com minimizar/maximizar/fechar.
- Preferência opcional de geometria persistida em window.json; tamanho lógico considerando DPI, recuperação de posição fora dos monitores, conservação do tamanho normal ao maximizar.

## Comunicação React–Rust

Comandos implementados no código Rust:

1. desktop_diagnostics: versão do pacote, ambiente Tauri, development/production, OS, versão/build Windows consultada em chave de registro somente leitura, arquitetura, diretório real, PID próprio, uptime, estado e disponibilidade de serviços.
2. storage_read_all: leitura dos registros próprios, sem argumento de caminho.
3. storage_write: grava somente performance, preferences, agents, models e scenarios; confirmação ok após sync e substituição atômica.
4. set_window_preferences: altera apenas a persistência opcional de geometria.
5. window_action: minimize/maximize/restore/close somente na janela main.

Abstração central `src/desktop/ipc.ts`: detecta web antes de importar Tauri, valida argumentos/respostas, erro tipado, timeout de 10 segundos. Dados inválidos ou indisponíveis não são convertidos em demonstração. Diagnóstico só exibe valores retornados; no navegador mostra IPC indisponível e OS/arquitetura não consultados.

## Armazenamento e ciclo de vida

Rust obtém app_local_data_dir, app_log_dir e app_cache_dir. Cria configurations, models, datasets, training-sessions e simulation-results. Configuração JSON total limitada a 1 MB, leitura limitada, mutex de acesso, gravação temporária/atômica, rejeição de links/reparse points em arquivos próprios e caminhos não fornecidos pelo frontend. Dados inválidos abortam a leitura sem sobrescrevê-los.

Frontend só hidrata dados após inicializar armazenamento nativo. Escritas são enfileiradas e aguardadas antes de atualizar registros/exibir sucesso. Não há fallback silencioso do desktop para navegador. Nenhum agente inicia automaticamente; reidratação força IDLE.

Listener de fechamento bloqueia agentes, aguarda a fila, solicita destruição da janela própria e salva geometria/log. Inicialização e encerramento registram startup/close_requested/shutdown em log JSONL rotativo. Não inicia subprocessos, Python ou agentes; portanto não cria processos filhos órfãos. Supervisão de processos Python futuros não foi antecipada.

## Segurança

Capabilities exclusivamente main local, sem origens remotas. Permissão própria allow-desktop-services mais core:event allow-listen/allow-unlisten. Sem core:default, shell, fs genérico, process, acesso arbitrário a arquivos, injeção de DLL ou leitura de memória alheia. Comandos conferem janela main. CSP ativa separada para dev/produção; connect-src só IPC e servidor Vite de desenvolvimento, sem wildcard. NSIS currentUser, sem privilégio administrativo da aplicação.

Captura, overlay, hardware, Python, visão, simulação, treino e agentes continuam não implementados. Autonomia continua exclusivamente no simulador próprio. Sem SQLite ou pacotes pesados de IA.

## Verificações efetivamente executadas

### Frontend / TypeScript

Compilação e verificação TypeScript pelo mecanismo automático da plataforma, com resultado “build OK” após alterações. Não foi executado manualmente o build do projeto web Lovable.

### Testes TypeScript

**50 testes aprovados em 8 arquivos**, Vitest com máximo de 2 workers:

- 13 perfis (15/30/60 FPS, 416/640 px, padrão e limites).
- 9 máquina de estados e emergência (atualizados para persistência assíncrona).
- 4 contratos da base.
- 9 navegação em 2 arquivos.
- 8 IPC (web bloqueado, respostas inválidas, erros tipados, chaves restritas, ações de janela, confirmação e serviços ausentes).
- 2 persistência nativa (aguarda confirmação; falha não cria fallback).
- 5 configuração Tauri (permissões, janela local, currentUser, destino estático e CSP).

Testes IPC usam mocks explicitamente; não são teste real do bridge Tauri.

### Rust

**6 testes de armazenamento aprovados** em harness isolado temporário que compila o arquivo real src-tauri/src/storage.rs com as dependências serde/serde_json/tempfile/url:

- Rejeição de chave/caminho arbitrário.
- Persistência e leitura de registros.
- Endpoint externo rejeitado.
- Dimensão de janela inválida rejeitada.
- Criação de diretórios próprios e evento startup.
- JSON corrompido não sobrescrito.

Não foi compilado/testado main.rs ou Tauri completo; os testes isolados não validam APIs Windows, JNI, WebView2, NSIS ou janela nativa. O harness temporário não faz parte do repositório; testes estão mantidos no módulo Rust para cargo test local.

### Configuração oficial / ambiente

tauri.conf.json validado contra https://schema.tauri.app/config/2 com jsonschema. CLI `tauri info` executada após disponibilizar liblzma neste sandbox: detectou configuração React/Vite/Tauri, mas **WebKitGTK 4.1 ausente** e ambiente Linux sem Windows. Isso impede homologar a aplicação nativa aqui. Nenhum binário foi produzido.

### Navegador

Playwright verificou as oito páginas tanto em localhost:8080 (SSR web) quanto em 127.0.0.1:1420 (entrada estática Vite em desenvolvimento), com:

- Perfil Econômico salvo e recuperado após reload.
- Agente criado/recuperado em IDLE, execução desabilitada, EMERGENCY_STOP e retorno a IDLE.
- Modelo e cenário cadastrados e registros recuperados.
- Diagnóstico web exibe indisponibilidade sem chamadas nativas; atualização IPC desabilitada.
- Nenhum pageerror nas verificações finais.
- Inspeção visual do diagnóstico desktop 1337×832 e celular 390×844, sem overflow horizontal.

A entrada estática foi exercitada em desenvolvimento, não foi executado desktop:frontend/desktop:build nesta sessão. Produção embutida, carregamento offline e CSP dentro do WebView2 ficam no checklist Windows. A interface com diagnósticos reais Tauri não foi exercitada end-to-end: requer execução nativa local.

## Arquivos criados

- desktop/index.html, desktop/src-entry.tsx, vite.desktop.config.ts.
- src/desktop/contracts.ts, ipc.ts, storage.ts, lifecycle.ts, diagnostics-panel.tsx, ipc.test.ts, storage.test.ts, config.test.ts.
- src/agents/record.ts e src/settings/preferences.ts (schemas compartilhados).
- src-tauri/src/storage.rs, src-tauri/permissions/desktop.toml e src-tauri/icons/{32x32.png,128x128.png,128x128@2x.png,icon.ico}.
- scripts/generate-desktop-icons.py, windows-check.ps1 e windows-build.ps1.
- docs/windows.md, docs/desktop-ipc.md e este relatório.

## Arquivos modificados

AGENTS.md, README.md, package.json, bun.lock, roadmap.md, src-tauri/Cargo.toml, build.rs, tauri.conf.json, capabilities/default.json, src/main.rs, README.md; src/routes/__root.tsx; src/components/nexa/app-shell.tsx; src/desktop/environment.ts; src/services/local-storage.ts; src/shared/local-registry.ts; src/stores/app-store.ts; src/settings/settings-page.tsx; src/agents/agents-page.tsx e machine.test.ts; src/models/models-page.tsx; src/training/training-page.tsx; docs/contracts.md e gitignore-local.txt.

Nenhum servidor Python ou migration SQLite executado. Nenhum dataset ou modelo pesado incluído.

## Pendências para homologação

1. Windows 11 x64 com Rust MSVC, C++ Build Tools, Windows SDK e WebView2: cargo test completo, desktop:dev, desktop:frontend e desktop:build.
2. Validar diagnóstico IPC real e persistência entre sessões; falhas de disco e encerramento sob gravação.
3. Validar janela, DPI 100/125/150%, monitores, recuperação de posição e tamanho.
4. Validar instalador NSIS currentUser, ícones, exports/vídeos, CSP e carregamento offline. Assinatura de código ainda não configurada; não desativar proteções Windows.
5. Aplicar exclusões no .gitignore do checkout local (arquivo protegido na plataforma); sugestões em docs/gitignore-local.txt, incluindo dist-desktop/ e src-tauri/target/gen.

Não afirmar homologação ou distribuir um executável como validado antes destas etapas. Instruções PowerShell, localização esperada dos executáveis e solução de problemas em docs/windows.md.
