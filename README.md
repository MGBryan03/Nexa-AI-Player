# Nexa AI Player · Fase 02

Fundação operacional preservada e implementação desktop Tauri 2 / Rust. **Fase aguardando validação local Windows**: não declarar o aplicativo nativo homologado até compilar e executar em Windows 11 x64.

## Desenvolvimento web

```sh
bun install
bun run dev
bun run test -- --maxWorkers=2
```

React 19, TypeScript strict, TanStack Start/Vite, Tailwind v4, shadcn/ui, Zustand e Zod. Oito rotas: /, /capture, /vision, /agents, /training, /models, /monitoring e /settings. A versão web SSR/Lovable permanece independente de Tauri e sem chamadas nativas.

## Desktop Windows

Instalar Rust stable MSVC, C++ Build Tools, Windows SDK, WebView2 e Bun. Nenhum Python, SQLite ou pacote pesado de IA necessário.

```powershell
bun install
bun run desktop:dev
# Após testar a janela:
powershell -NoProfile -File .\scripts\windows-check.ps1
powershell -NoProfile -File .\scripts\windows-build.ps1
```

Tauri inicia uma entrada estática Vite separada em 127.0.0.1:1420 e embute `dist-desktop` em produção. Reutiliza a mesma árvore TanStack e os componentes, sem Electron ou servidor SSR dentro do desktop. Bundle NSIS habilitado para usuário atual, sem administrador; assinatura ainda não configurada.

## Implementado nesta fase

- IPC Rust para versão, OS/build Windows, arquitetura, diretório, PID próprio, uptime, estado e disponibilidade de serviços.
- Diagnóstico em Configurações: dados nativos obtidos ou estado explícito de indisponibilidade no navegador.
- Diretórios do usuário para configurações/logs/cache/modelos/datasets/sessões/resultados.
- Persistência JSON nativa restrita a cinco registros, respostas validadas, escrita atômica e confirmação antes de anunciar sucesso. Web mantém localStorage.
- Janela principal nativa, dimensões lógicas/DPI, minimizar/maximizar/restaurar/fechar, persistência opcional de geometria e recuperação off-screen.
- Inicialização controlada, eventos de lifecycle, fila de gravação no encerramento; nenhum processo filho ou agente iniciado.
- Ícone NEXA, capabilities mínimas, CSP ativa e scripts PowerShell.

## Funcionalidades anteriores preservadas

Dashboard, sidebar, painéis de captura, perfis, registro de agentes e cenários, metadados de modelos com import/export JSON, vídeo local, logs e emergência. Nenhum agente inicia automaticamente; execução continua bloqueada porque o simulador não foi implementado. Demonstrações continuam identificadas e metas não equivalem a medições.

## Ainda não implementado / não validado

Captura nativa, listagem de janelas externas, overlay, telemetria hardware, backend Python, visão, simulação, treinamento, execução autônoma e SQLite. Não há instalador/executável Windows entregue. Não houve compilação/execução nativa nem validação DPI/NSIS/WebView2 Windows neste ambiente. Não foi iniciada a Fase 03.

Dados web não são migrados silenciosamente para o desktop. `.gitignore` é protegido pela plataforma: aplicar `docs/gitignore-local.txt` no checkout local antes de gerar target/dist-desktop/gen/datasets/pesos. Não versionar artefatos gerados.

## Documentação

- `docs/windows.md`: pré-requisitos, comandos PowerShell, artefatos e checklist de homologação.
- `docs/desktop-ipc.md`: comandos, erros, lifecycle e permissões.
- `docs/relatorio-fase-02.md`: implementações, verificações, arquivos e pendências.
- `docs/contracts.md`: contratos de serviços futuros da fundação.

Hardware de referência: i7-11800H, GTX 1650, 8 GB RAM, Windows 11 x64; possível coexistência com BlueStacks. Sem privilégios elevados, evasão antitrapaça, DLL injection ou acesso à memória alheia.
