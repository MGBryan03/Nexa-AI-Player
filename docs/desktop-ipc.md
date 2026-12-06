# IPC desktop — Fase 02

A camada `src/desktop/ipc.ts` detecta o ambiente antes de importar @tauri-apps/api/core. Nenhum invoke ocorre no navegador. Respostas são validadas com Zod; falhas preservam código tipado e não geram dados simulados. Comandos são permitidos apenas para a janela main local.

| Comando | Argumentos | Resposta / efeito |
|---|---|---|
| desktop_diagnostics | nenhum | versão package_info, ambiente, modo, OS/versão Windows consultada, arquitetura, PID próprio, uptime, estado, diretórios, serviços e checks |
| storage_read_all | nenhum | cinco registros permitidos validados; leitura sem caminho fornecido pelo cliente |
| storage_write | key enum, value JSON | confirmação ok somente após gravação atômica e sync; 1 MB máximo por arquivo total |
| set_window_preferences | remember boolean | grava preferência opcional de geometria |
| window_action | minimize/maximize/restore/close | somente janela principal; close após fila de gravação confirmada |

Erros: INVALID_ARGUMENT, IO, SHUTTING_DOWN em Rust; UNAVAILABLE, INVALID_RESPONSE e IPC na camada React. Nenhum comando genérico de processo ou arquivo. Capabilities: allow-desktop-services e listen/unlisten de eventos, sem core:default ou permissão shell/fs.

Inicialização: cria diretórios próprios, valida registros, restaura geometria opcional, registra startup e inicializa IPC/storage antes de hidratar os agentes. Estado reidratado sempre IDLE. Encerramento: listener bloqueia agentes, aguarda a fila de gravações, solicita fechamento, salva geometria e registra eventos; RunEvent registra shutdown uma única vez. Não são iniciados processos filhos: nenhum Python/agent orphan pode ser criado por esta implementação. O gerenciamento de um backend filho futuro permanece contrato, não função atual.

Versão OS: Windows CurrentBuildNumber, UBR e DisplayVersion consultados no registro em modo leitura. Se consulta obrigatória falha, osVersion é null. Não há leitura de memória de processos de terceiros. Caminhos são retornados pelo Tauri, não inferidos no navegador.

Serviços implementados declarados no diagnóstico: diagnostics, storage, windowManagement. Captura, monitoramento de hardware, Python, visão, simulador e agentes continuam false. O contrato FutureDesktopServices prepara captura autorizada, overlay, backend e hardware, sem executá-los.

Referências oficiais: https://v2.tauri.app/security/capabilities/ , https://v2.tauri.app/security/permissions/ , https://docs.rs/tauri-build/latest/tauri_build/struct.AppManifest.html .
