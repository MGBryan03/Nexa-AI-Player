# Windows 11 x64 — Fase 02

**Estado: aguardando validação local.** A aplicação nativa não foi compilada ou executada em Windows neste ambiente. A interface web e a entrada desktop em desenvolvimento foram verificadas; isso não homologa o executável Windows.

## Pré-requisitos

1. Windows 11 x64 atualizado; hardware de referência i7-11800H, GTX 1650, 8 GB RAM.
2. Git, Bun, Rust stable via rustup com toolchain `stable-x86_64-pc-windows-msvc`.
3. Visual Studio 2022 Build Tools: workload **Desktop development with C++**, MSVC e Windows SDK. A instalação dos pré-requisitos pode pedir elevação; o Nexa não a exige para executar.
4. Microsoft Edge WebView2 Runtime. Windows 11 normalmente o inclui. O instalador NSIS configurado pode baixar o bootstrapper quando faltar; o download exige internet.

Consulte https://v2.tauri.app/start/prerequisites/ e https://www.rust-lang.org/tools/install . Não é necessário instalar Python, CUDA, SQLite ou bibliotecas de IA para esta fase.

## Clonagem e instalação (PowerShell)

```powershell
# Substitua pelo endereço do seu repositório.
git clone <URL_DO_SEU_REPOSITORIO> nexa-ai-player
Set-Location nexa-ai-player
bun install
rustup default stable-x86_64-pc-windows-msvc
```

Antes de compilar, aplique `docs/gitignore-local.txt` ao .gitignore do checkout local. Esse arquivo é protegido pela plataforma e não foi alterado daqui. Não versionar `target`, `dist-desktop`, `gen`, modelos, datasets ou ambientes virtuais.

## Execução web

```powershell
bun run dev
```

Abra o endereço exibido. O servidor de desenvolvimento usa a porta 8080. Nenhuma chamada Tauri ocorre no navegador. Os dados web ficam na origem do navegador.

## Execução desktop

```powershell
bun run desktop:dev
```

Tauri inicia a entrada estática Vite em **127.0.0.1:1420**, compila Rust e abre a janela Nexa AI Player. Não iniciar `desktop:web` simultaneamente: a porta é exclusiva. `desktop:web` sozinho é útil para testar a interface estática no navegador, mas não oferece IPC.

O desktop reutiliza as oito rotas TanStack e os componentes existentes. Não executa o servidor Cloudflare, não depende de publicação e não usa Electron.

## Testes e compilação

```powershell
powershell -NoProfile -File .\scripts\windows-check.ps1
bun run desktop:frontend    # somente arquivos estáticos
bun run desktop:dev         # validação manual da janela
powershell -NoProfile -File .\scripts\windows-build.ps1
```

Scripts disponíveis: desktop:web, desktop:frontend, desktop:preview, desktop:dev, desktop:build, desktop:check e desktop:test:rust. O script Windows aborta quando um comando falha; teste Rust limitado a 2 jobs para o hardware de referência.

## Homologação da Fase 07.1 (v0.7.1) — comandos e verificações

A Fase 07.1 corrige geometria por eventos, reutilização de HWND, ciclo de vida dos hooks, estados iniciais da seleção, integração com o Resource Management Engine, concorrência/revisões, deduplicação e DPI. Rode na ordem:

```powershell
bun run test -- --maxWorkers=2
bunx tsc --noEmit
bun run backend:test
bun run desktop:check
cargo check --manifest-path src-tauri/Cargo.toml
cargo test --manifest-path src-tauri/Cargo.toml --jobs 2
bun run desktop:dev
bun run desktop:build
```

O `scripts/windows-check.ps1` já executa `bun run test`, `bunx tsc --noEmit`, `bun run backend:test`, `bun run desktop:check` e `cargo test` (o `desktop:dev` e o `desktop:build` continuam manuais, pois abrem janela e geram o instalador).

Verificações manuais no Windows (além do checklist geral):

- **Geometria por evento:** mover/redimensionar a janela selecionada atualiza a geometria na página sem depender da descoberta periódica; o título muda sem re-listar.
- **HWND reutilizado:** fechar a janela selecionada e abrir outra que reutilize o HWND invalida a seleção (LOST) e pede nova autorização — nunca associa à janela errada.
- **Hook:** sair da página Windows e voltar não duplica listeners; fechar o app não deixa a thread `nexa-win-events` pendurada; o status mostra `hook_events_dropped: 0` em uso normal.
- **Estados iniciais:** selecionar uma janela já minimizada mostra MINIMIZED; uma oculta, HIDDEN.
- **Recursos fora da página:** com o app em estado CRÍTICO, a descoberta opcional fica suspensa mesmo sem a página Windows aberta; o consumidor `window_manager` aparece como `ACTIVE` (P1, 10 MB) no diagnóstico de recursos.
- **DPI:** mover a janela entre monitores com escalas diferentes atualiza monitor, DPI e geometria; `status.dpi_awareness` mostra `per_monitor_v2`.
- **Limitação conhecida:** não existe garantia absoluta de identidade baseada só em HWND e PID — se uma janela for destruída e recriada pelo mesmo processo com o mesmo HWND, o registro gera uma nova identidade e a seleção anterior é invalidada (ver `docs/relatorio-fase-07.md`, seção 0.1, item 6).

## Homologação da Fase 08 (v0.8.0) — comandos e verificações

A Fase 08 implementa o motor de captura visual em tempo real da janela autorizada (Windows Graphics Capture / Direct3D 11), corrige as ressalvas de concorrência e revisão da Fase 07.2 (itens 4.1–4.3) e padroniza a codificação UTF-8 do relatório da Fase 07 (item 4.4). Rode na ordem:

```powershell
bun run test -- --maxWorkers=2
bunx tsc --noEmit
bun run backend:test
bun run desktop:check
cargo check --manifest-path src-tauri/Cargo.toml
cargo test --manifest-path src-tauri/Cargo.toml --jobs 2
bun run desktop:dev
bun run desktop:build
```

Verificações manuais no Windows (além do checklist geral):

- **Autorização explícita:** selecionar uma janela na página Janelas não inicia captura nenhuma; só o checkbox de autorização + "Iniciar captura" na Central de captura cria a sessão.
- **Sessão única:** iniciar duas vezes seguidas mantém uma única sessão ativa; encerrar e iniciar de novo cria uma sessão independente (novo `session_id`).
- **Prévia:** com a janela capturada, a prévia mostra o conteúdo real (máx. 320×180, proporção preservada); os bytes nunca passam por eventos JSON.
- **Pausa manual:** pausar suspende a entrega; com o backend em estado CRÍTICO a captura suspende, e ao voltar para NORMAL ela retoma — mas uma pausa manual nunca é anulada automaticamente.
- **Origem perdida:** minimizar a janela suspende a captura (indisponibilidade); restaurar revalida e retoma; fechar a janela encerra a sessão; substituir a seleção encerra a sessão anterior sem migrar para a outra janela.
- **Redimensionamento:** redimensionar a janela reconfigura o frame pool; quadros de sessão anterior são descartados.
- **Recursos:** o consumidor `visual_capture` aparece como `ACTIVE` (P2, 50 MB) no diagnóstico de recursos, ao lado do `window_manager` (P1, 10 MB).
- **Medições pendentes (item 4.5):** CPU, RAM, latência de enumeração e de atualização de geometria no Windows, e a estabilidade de 30 min com captura ativa — registrar os valores medidos em `docs/relatorio-fase-08.md`, sem inventar números.

## Homologação da Fase 08.1 (v0.8.1) — verificações adicionais

Os comandos são os mesmos da Fase 08 (acima). Verificações manuais adicionais no Windows:

- **Nitidez da prévia:** com a janela WhatsApp 1920×1032 (a do print do Miguel), a prévia 640×344 mostra texto legível, sem borrão; o rodapé exibe **v0.8.1**.
- **FPS real:** perfil Balanced sustenta ~30 FPS e Extreme ~60 FPS (antes, teto de ~20 FPS para todos).
- **Pressão crítica:** com o backend em CRÍTICO, a captura suspende e **permanece suspensa** nos ticks seguintes; ao recuperar, só retoma se não houver pausa manual nem outros motivos.
- **Redimensionamento:** redimensionar a janela durante a pausa reconfigura antes da retomada; quadros da configuração anterior não reaparecem.
- **Registro de recursos:** sem sessão, o consumidor `visual_capture` aparece como **INACTIVE, 0 MB** (antes: ACTIVE/50 MB fixos); com sessão ativa, ACTIVE com a RAM medida.
- **Backend desconectado:** com o backend fora do ar, a captura segue a política conservadora (sem NORMAL inventado) e o registro não é atualizado.
- **Medições pendentes (item 18):** inicialização < 2 s; Low 15 FPS; Balanced 30 FPS se sustentável; Extreme 60 FPS experimentais; latência < 20 ms; CPU adicional em Low < 5 p.p.; RAM adicional em Low < 50 MB; até 3 buffers; memória gráfica medida separadamente; estabilidade 30 min; zero sessões abandonadas; zero processos/WebSockets adicionais — registrar os valores medidos em `docs/relatorio-fase-08.md`, sem inventar números.

## Artefatos após compilação bem-sucedida

- Executável: `src-tauri\target\release\nexa-ai-player.exe`.
- Instalador NSIS: `src-tauri\target\release\bundle\nsis\*.exe`.
- Interface embutida: `dist-desktop\index.html` e assets locais.

Não há executável ou instalador entregue nesta fase. A assinatura de código não está configurada; Windows pode apresentar aviso de editor desconhecido. Não desative SmartScreen nem outras proteções para testar. Distribuição assinada exige certificado do proprietário.

## Diretórios e dados

Rust obtém `app_local_data_dir`, `app_log_dir` e `app_cache_dir` do Tauri. Em Windows, os dados normalmente ficam no perfil do usuário sob `%LOCALAPPDATA%\app.nexa.player`; use o caminho **efetivamente mostrado no diagnóstico**, não presuma o caminho exato.

Subdiretórios: configurations, models, datasets, training-sessions, simulation-results; logs/cache usam os caminhos apropriados retornados pelo sistema. `configurations/records.json` armazena apenas as cinco chaves permitidas (performance, preferences, agents, models, scenarios). `window.json` armazena a preferência opcional de geometria. Não há SQLite.

Os registros web não são copiados silenciosamente para o desktop. Modelos podem ser exportados/importados como metadados JSON; não existe migração automática geral.

## Checklist de homologação local

- Abrir as oito páginas; cadastrar, salvar e reabrir agente/modelo/cenário.
- Confirmar a versão 0.2.0, OS/build obtido do registro Windows, arquitetura, PID próprio e diretórios no diagnóstico.
- Confirmar falhas de leitura/gravação visíveis, sem fallback silencioso para navegador.
- Minimizar/maximizar/restaurar pela barra de título Windows; redimensionar e fechar.
- Ativar “Lembrar tamanho e posição”; fechar e reabrir; desconectar monitor e testar recuperação da janela.
- Testar DPI 100%, 125% e 150%, e diferentes monitores/resoluções.
- Fechar durante gravação e confirmar logs de startup/close_requested/shutdown; nenhum filho Python deve existir.
- Compilar NSIS, instalar como usuário atual e executar sem administrador.
- Validar CSP, carregamento offline, vídeos e exportações dentro do WebView2.
- Reabrir com agentes em IDLE; execução segue bloqueada pois simulador está ausente.

## Solução de problemas

| Problema | Ação |
|---|---|
| `link.exe`/SDK ausente | Instalar workload C++ e reiniciar o terminal |
| WebView2 ausente | Instalar o runtime oficial da Microsoft |
| Porta 1420 ocupada | Encerrar apenas a própria sessão desktop:web anterior, não processos de terceiros |
| Janela vazia | Verificar dist-desktop/index.html e executar desktop:frontend; não apontar para dist/client |
| IPC indisponível no navegador | Comportamento esperado; usar desktop:dev |
| Erro de arquivo JSON | Fazer backup e corrigir o arquivo identificado no diretório do app; conteúdo inválido não é sobrescrito |
| Diretório sem acesso | Verificar permissões do perfil; não executar como administrador como solução genérica |
| Build lento/alta RAM | `CARGO_BUILD_JOBS=2` no ambiente PowerShell: `$env:CARGO_BUILD_JOBS="2"` |

## Segurança

Janela main local, sem origens remotas autorizadas. Cinco comandos próprios allowlisted; somente eventos listen/unlisten de core. Sem shell, fs genérico, injeção de DLL, acesso à memória alheia ou execução de processos. Rust rejeita chaves/caminhos arbitrários e links/reparse points nos arquivos próprios. A captura visual (Fase 08) só observa a janela explicitamente autorizada: sem gravação automática em disco, sem envio de imagens para servidores externos e sem contorno de proteções de conteúdo; autonomia segue exclusiva ao simulador próprio não implementado.
