# Tauri 2 — Fase 02

Projeto Rust com IPC implementado para diagnóstico do aplicativo, leitura/gravação de registros próprios, preferência de janela e ações sobre a janela principal. Configuração de dev Vite dedicada em 127.0.0.1:1420; produção usa `dist-desktop`, não `dist/client` ou servidor SSR.

Instalador NSIS por usuário, ícone próprio, janela redimensionável com barra Windows nativa. Dados em diretórios do perfil do usuário obtidos pelo Tauri; JSON limitado e gravação atômica. Sem SQLite, plugins shell/fs, Python ou captura.

**Aguardando validação local Windows**: não houve compilação/execução Tauri neste ambiente Linux sem WebKitGTK. Testes Rust de armazenamento isolado e testes TypeScript foram executados, não equivalem a homologação nativa.

Instruções completas: `docs/windows.md`. Relatório: `docs/relatorio-fase-02.md`.
