# Relatório técnico — Nexa AI Player, Fases 01 e 01.1

## Resultado e escopo

Fundação web operacional entregue. A Fase 01.1 prevalece: Tauri 2 substitui Electron na preparação desktop. Não foi iniciada a Fase 02. **A consolidação desktop não está homologada nem a totalidade dos critérios está concluída:** há pendências locais descritas abaixo.

## Arquitetura implementada

React 19, TypeScript strict, TanStack Start/Vite (preservados para compatibilidade Lovable), Tailwind v4 com tokens OKLCH, shadcn/ui, Lucide, Zustand e Zod. Regras puras, contratos, armazenamento e UI separados por domínios. Não há Cloud obrigatório, chaves privadas, bibliotecas pesadas de IA ou dependência Electron.

Domínios em `src`: core, desktop, capture, vision, agents, training, simulation, models, telemetry, settings, shared, services, types, stores; hooks e components existentes preservados. Rotas distintas para os oito módulos. Esqueleto Rust/Tauri em src-tauri. Contratos Python 3.11 e schema SQLite proposto em backend. Diretórios models, datasets, simulation, training, tests, scripts e docs preparados sem artefatos pesados.

## Funcionalidades reais

1. Dashboard navegável; serviços ausentes explicitamente identificados e métricas não medidas exibidas como “—”.
2. Sidebar recolhível, layouts desktop/celular, painéis de captura redimensionáveis em desktop.
3. Perfis Econômico (15 FPS, 416×416, efeitos reduzidos), Equilibrado inicial (30 FPS, 640×640, adaptativo), Desempenho experimental (60 FPS, resolução editável, preferência GPU). Configurações validadas e persistidas no navegador.
4. Cadastro/exclusão local de agentes, sempre em IDLE; estados operacionais completos, máquina testada e bloqueio centralizado de emergência. RESET e recarregamento não iniciam execução.
5. Cenários locais com seed, episódios e recompensas. Sem sessões fictícias.
6. Metadados de modelos com versão/formatos; importação JSON validada e exportação. Não importa pesos ONNX/PyTorch.
7. Vídeo local reproduzido sem upload. Captura nativa permanece desabilitada, mesmo após consentimento.
8. Logs reais da sessão, filtros e exportação; limites de 200 eventos. Arena e gráfico ilustrativos identificados como demonstração.
9. Validação de endpoint loopback; origem externa rejeitada. Camada detecta web/Tauri sem chamadas nativas no navegador.
10. Tratamento de erros de operação centralizado, boundary raiz existente preservado e avisos na interface. Estados vazios e de desconexão explícitos.

## Contratos e preparação local

BackendService, CaptureService, VisionService, AgentService, ResourceController, SimulationService, TrainingService, LocalStorageService, DesktopBridge e Telemetry. Envelopes versionados, schema de telemetria e validação de configuração. ResourceController prevê descarte de frames antigos, trim de fila, unload, suspensão, throttling e corte crítico. Estes controles **não operam** nesta fase.

Tauri 2: Cargo.toml, build.rs, main.rs, configuração e capabilities mínimas, sem plugins de shell, captura ou processos. Bundle desabilitado até existir entrada desktop estática compatível com roteamento. O dist/client do TanStack não é um aplicativo offline autônomo. Não há build Rust/Windows, instalador ou binário validado.

Backend: requirements separados (desenvolvimento com FastAPI, Uvicorn, Pydantic e pytest; inferência/treinamento vazios), contratos Python e schema SQL não aplicado. Sem app.py, servidor, WebSocket, SQLite ativo ou gerenciamento de subprocessos. Limites, autenticação por sessão, CORS/Host/Origin e ciclo de vida documentados para implementação posterior. Não há backend funcional em produção disfarçado de conexão local.

## Arquivos criados e modificados

- Modificados: AGENTS.md, README.md, package.json, bun.lock, src/styles.css, src/components/ui/button.tsx, src/components/ui/dialog.tsx, src/routes/__root.tsx e src/routes/index.tsx. routeTree.gen.ts regenerado automaticamente.
- Criados: src/core/performance.ts e performance.test.ts; src/agents/machine.ts, machine.test.ts, agents-page.tsx; src/capture/capture-page.tsx; src/vision/vision-page.tsx; src/training/scenario.ts e training-page.tsx; src/models/registry.ts e models-page.tsx; src/telemetry/monitoring-page.tsx; src/settings/settings-page.tsx; src/desktop/environment.ts; src/types/contracts.ts e contracts.test.ts; src/stores/app-store.ts; src/services/local-storage.ts; src/shared/navigation.ts, errors.ts e local-registry.ts; src/simulation/README.md.
- UI criada: src/components/nexa/app-shell.tsx, shared.tsx, form-fields.tsx, arena.tsx, performance-chart.tsx e dashboard.tsx.
- Rotas criadas: capture.tsx, vision.tsx, agents.tsx, training.tsx, models.tsx, monitoring.tsx e settings.tsx em src/routes.
- Teste criado: src/test/nexa-routing.test.ts.
- Desktop criado: src-tauri/Cargo.toml, build.rs, src/main.rs, tauri.conf.json, capabilities/default.json e README.md.
- Backend criado: backend/contracts.py, schema.sql, requirements-dev.txt, requirements-inference.txt, requirements-training.txt e README.md.
- Documentação criada: docs/contracts.md, docs/gitignore-local.txt, este relatório, roadmap.md e README.md nos diretórios models, datasets, simulation, training, tests e scripts.

## Testes e verificações realizadas

**35 testes passaram em 5 arquivos**, executados com Vitest e máximo de 2 workers: 13 perfis, 9 segurança/estados, 4 contratos e 9 navegação (incluindo teste existente). Testes concretos verificam 15/30/60 FPS, 416/640 px, perfil inicial, efeitos, adaptatividade, segurança, emergência e restrição ao simulador.

Compilação e TypeScript verificados pelo mecanismo automático da plataforma; última verificação exibiu “build OK”. Não foi executado build/typecheck manual.

Playwright: oito páginas abertas sem erros de execução; perfil Econômico salvo e recuperado após reload; agente cadastrado em IDLE, execução desabilitada, emergência EMERGENCY_STOP e liberação para IDLE; cenário salvo; modelo exportado, removido e reimportado; vídeo MP4 local carregado (320×240); captura continua desabilitada após consentimento; painel redimensionado; endereço https://example.com rejeitado. Inspeção visual desktop 1440×1000 e celular 390×844, sem overflow horizontal.

Não houve teste de hardware, FPS real, VRAM, CUDA, Rust, FastAPI, SQLite ou instalador Windows; não afirmar validação destes itens.

## Limitações e pendências

- `.gitignore` é protegido pela plataforma e não pôde ser alterado. Regras sugeridas estão em docs/gitignore-local.txt; precisam ser aplicadas no checkout local antes de gerar ambientes Python, target Rust, datasets ou pesos. Nenhum desses artefatos foi adicionado.
- Tauri preparado como esqueleto, sem compilação no Windows. Instalar Rust stable, Visual Studio C++ Build Tools e WebView2; testar Tauri dev com interface em localhost:8080.
- Produção desktop offline precisa de entrada estática e verificação de navegação profunda, CSP, assets e dados locais. Bundle permanece desabilitado.
- Python 3.11/FastAPI/WebSocket/SQLite não instalados nem executados. Dependências opcionais e contratos não equivalem a implementação funcional.
- Process lifecycle, permissões finas, autenticação local e desconexões de serviços reais dependem dos adaptadores futuros.
- Configurações e registros pertencem ao navegador/origem atual; não são sincronizados nem migrados automaticamente ao desktop. Logs são somente da sessão.
- Orçamentos RAM/fila, preferência GPU e adaptatividade são intenções de configuração; exigem monitoramento local antes de serem aplicados.

## Preparação para futura Fase 02, sem iniciá-la

Homologar base Windows/Tauri, implementar persistência SQLite e backend loopback autenticado, conexão com timeout/desconexão, monitoramento real limitado ao hardware, captura autorizada e simulador próprio. Só depois implementar inferência e treino opcionais, sob demanda, com testes e orçamentos de memória. Não executar ações autônomas em Brawl Stars, BlueStacks ou outros aplicativos externos.
