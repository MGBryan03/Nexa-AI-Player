# Nexa AI Player — Backend Local (Fase 03.1)

Núcleo de processamento local em **Python 3.11 + FastAPI + Uvicorn**, projetado para operar exclusivamente na interface local IPv4 (`127.0.0.1` / `localhost`) com baixo consumo de recursos (hardware alvo: Intel Core i5-9300H, 8 GB RAM, GTX 1650).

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
3. **Iniciar o servidor local (`http://127.0.0.1:8765`):**
   ```bash
   bun run backend:start
   ```
4. **Executar linter e testes automatizados (23 testes):**
   ```bash
   bun run backend:lint
   bun run backend:test
   ```
5. **Executar teste de estabilidade contínua (15 minutos):**
   ```bash
   backend/.venv/Scripts/python.exe backend/scripts/stability_test.py 900
   ```

## Endpoints Disponíveis (`/api/v1`)
- `GET /` — Identidade, versão (`0.3.1`), ambiente e URLs de documentação OpenAPI (`/docs`, `/openapi.json`).
- `GET /api/v1/health` — Saúde operacional (`healthy` ou `degraded`), uptime e resumo dos 10 serviços.
- `GET /api/v1/system/info` — Informações reais de SO, CPU, runtime Python e status explicito de GPU (`NOT_IMPLEMENTED` até Fase 05).
- `GET /api/v1/system/metrics` — Métricas reais de CPU, RAM e processo servidas via cache periódico (`sample_age_seconds`, `is_stale`, `sample_sequence`).
- `GET /api/v1/services` — Estado em tempo real dos 10 serviços internos do sistema.
