# Nexa AI Player — Backend Local (v0.3.0)

Núcleo de processamento local em Python para o **Nexa AI Player**, independente da interface gráfica, responsável por monitoramento real de hardware, gerenciamento centralizado de serviços e base estrutural para os futuros motores de visão, simulação e agentes.

## Arquitetura Implementada

```text
backend/
├── app/
│   ├── api/            # Roteamento e endpoints versionados (/api/v1)
│   ├── core/           # Configurações (Pydantic Settings), logs JSON e exceções globais
│   ├── schemas/        # Contratos de entrada/saída e modelos Pydantic
│   ├── services/       # Registro de estados dos módulos e coleta real via psutil
│   └── main.py         # Fábrica da aplicação FastAPI e ciclo de vida (lifespan)
├── tests/              # Suíte automatizada (Pytest + HTTPX)
├── run.py              # Ponto de entrada Uvicorn com verificação de conflito de porta
├── .env.example        # Modelo de variáveis de ambiente
├── requirements.txt    # Dependências mínimas de execução
├── requirements-dev.txt# Dependências de testes e lint (Pytest, HTTPX, Ruff)
└── requirements-lock.txt# Versões exatas congeladas
```

## Instalação e Execução (via Bun na raiz do projeto)

1. **Criar ambiente virtual e instalar dependências:**
   ```bash
   bun run backend:setup
   ```
2. **Validar ambiente e dependências:**
   ```bash
   bun run backend:check
   ```
3. **Iniciar o servidor local (`http://127.0.0.1:8765`):**
   ```bash
   bun run backend:dev
   ```
4. **Executar lint e testes automatizados:**
   ```bash
   bun run backend:lint
   bun run backend:test
   ```

## Endpoints Disponíveis

| Método | Rota | Descrição |
| :--- | :--- | :--- |
| `GET` | `/` | Identificação do backend, versão e links da documentação |
| `GET` | `/api/v1/health` | Estado de saúde, uptime e resumo dos serviços |
| `GET` | `/api/v1/system/info` | Dados estáticos de SO, CPU, Python e status da GPU |
| `GET` | `/api/v1/system/metrics` | Métricas reais em tempo real de CPU, RAM e processo |
| `GET` | `/api/v1/services` | Estado operacional dos 10 módulos internos |
| `GET` | `/docs` | Documentação interativa Swagger UI |
| `GET` | `/openapi.json` | Especificação OpenAPI 3.x |

## Segurança e Limitações Conhecidas

* **Isolamento de rede:** O servidor valida e restringe o bind estritamente a interfaces de loopback (`127.0.0.1`, `localhost`, `::1`).
* **CORS:** Nenhum CORS irrestrito está habilitado nesta fase.
* **Autenticação IPC:** A comunicação autenticada entre o desktop Tauri/Rust e o backend Python será implementada na **Fase 04**.
* **GPU (GTX 1650):** O monitoramento avançado via NVML/CUDA não faz parte desta fase (planejado para a **Fase 05**), sendo retornado explicitamente como `NOT_IMPLEMENTED`.
