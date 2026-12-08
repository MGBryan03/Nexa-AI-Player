# Nexa AI Player — Backend Local (v0.8.0)

Núcleo de processamento local em **Python 3.11 + FastAPI + Uvicorn**, projetado para operar exclusivamente na interface local IPv4 (`127.0.0.1:8765`) sob supervisão do runtime desktop Tauri/Rust.

## Requisitos de Ambiente
- **Python 3.11.x** (obrigatório; versões distintas são bloqueadas pelos scripts de setup/verificação)
- Dependências travadas em `requirements-lock.txt`

## Configuração e Execução

1. **Criar o ambiente virtual e instalar dependências congeladas:**
   ```bash
   bun run backend:setup
   ```
2. **Validar integridade do ambiente:**
   ```bash
   bun run backend:check
   ```
3. **Iniciar manualmente em modo desenvolvimento (`http://127.0.0.1:8765`):**
   ```bash
   bun run backend:dev
   ```
4. **Executar linter e testes automatizados:**
   ```bash
   bun run backend:lint
   bun run backend:test
   ```

## Contrato de Endpoints (`/api/v1` · Versão `0.8.0`)

- `GET /` *(público local)* — Identidade (`Nexa AI Player Local Backend`), versão (`0.8.0`), `protocol_version` (`0.8.0`) e `instance_id`.
- `GET /api/v1/health` *(requer `X-Nexa-Token`)* — Saúde operacional, PID do processo Python, `instance_id`, `protocol_version`, uptime e estado de telemetria.
- `GET /api/v1/system/info` *(requer `X-Nexa-Token`)* — Informações reais de SO, CPU, RAM, runtime Python, `instance_id` e status explícito de GPU.
- `GET /api/v1/system/metrics` *(requer `X-Nexa-Token`)* — Métricas reais de CPU, RAM e disco via cache periódico (`sample_age_seconds`, `stale`).
- `GET /api/v1/services` *(requer `X-Nexa-Token`)* — Estado em tempo real dos serviços internos do sistema.
- `POST /api/v1/system/shutdown` *(requer `X-Nexa-Token`)* — Encerramento gracioso autenticado invocado pelo supervisor Rust.
- `WS /api/v1/ws/telemetry` *(requer `X-Nexa-Token`)* — Stream de telemetria em tempo real carimbado com `instance_id` e `protocol_version`.
