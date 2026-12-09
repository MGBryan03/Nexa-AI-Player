# Nexa AI Player · v0.9.1 (Fase 09.1 — Consolidação operacional, segurança e gerenciamento inteligente do overlay)

Aplicação desktop nativa (**Tauri 2 + Rust + React 19**) integrada ao backend local de processamento (**Python 3.11 + FastAPI + Uvicorn**) exclusivamente via loopback IPv4 (`127.0.0.1:8765`).

## Arquitetura de Comunicação & Segurança (v0.9.1)

- **Supervisor único de processo**: O runtime nativo **Rust** é o único responsável por iniciar, monitorar e encerrar o processo filho Python (`backend/run.py`), garantindo desligamento gracioso sem processos órfãos.
- **Autenticação efêmera por instância**: A cada inicialização, o Rust gera um `NEXA_SESSION_TOKEN` criptograficamente aleatório (32 bytes / 64 hex) injetado apenas via variável de ambiente ao processo filho, exigido via cabeçalho `X-Nexa-Token` em todas as rotas HTTP protegidas e no handshake WebSocket.
- **Identidade única de instância (`instance_id`) e protocolo (`0.8.1`)**: O backend gera um `instance_id` exclusivo por execução e o valida continuamente nos endpoints HTTP e nos quadros WebSocket de telemetria, impedindo conexão silenciosa com instâncias antigas ou processos externos na porta `8765`.
- **Logs sanitizados**: Tokens e cabeçalhos sensíveis são mascarados (`[REDACTED]`) antes de qualquer armazenamento ou emissão para a Central de Diagnóstico.
- **Isolamento local estrito**: Bind exclusivo em `127.0.0.1` (sem exposição LAN/WAN), sem privilégios elevados, sem injeção em processos externos e sem acesso à memória de terceiros.

## Requisitos de Ambiente

- **Bun** (gerenciador e build frontend)
- **Rust stable (MSVC)** + Windows SDK + WebView2 (para runtime desktop Tauri 2)
- **Python 3.11.x** (obrigatório para o ambiente virtual `backend/.venv`)

## Comandos Principais

```sh
# 1. Instalar dependências frontend e preparar ambiente Python 3.11
bun install
bun run backend:setup
bun run backend:check

# 2. Executar em modo Desktop Tauri (inicia UI + supervisor Rust + backend Python)
bun run desktop:dev

# 3. Executar suíte completa de testes e linters das 3 camadas
bun run backend:lint
bun run backend:test
bun run desktop:test:rust
bun run test
```

## Escopo Atual & Próximas Fases

- **Implementado e validado (v0.8.4)**: Orquestração Rust <-> Python, autenticação local por token efêmero, telemetria real de CPU/RAM/Disco em tempo real via WebSocket, detecção de conflito de porta/instância, Central de Diagnóstico com logs sanitizados e persistência JSON atômica nativa, gerenciamento inteligente de janelas externas no Windows (inventário, seleção, acompanhamento, monitores e DPI) e captura visual em tempo real da janela autorizada (Windows Graphics Capture / Direct3D 11 — Fase 08).
- **Ainda não implementado**: Overlay, inferência GPU/visão computacional, ambiente de simulação e execução autônoma de agentes.
