# Backend local — contratos, não implementação

Python 3.11, FastAPI, WebSocket e SQLite estão planejados. `contracts.py` define mensagens; `schema.sql` propõe o armazenamento. Nenhum servidor, endpoint, banco ou processo Python é iniciado pela interface. Dependências opcionais separadas entre desenvolvimento, inferência e treinamento. Nenhuma biblioteca pesada instalada.

Preparação no Windows: `py -3.11 -m venv .venv`, `.venv\Scripts\activate`, `pip install -r backend/requirements-dev.txt`. Isto prepara dependências, não disponibiliza um serviço; não existe `app.py` executável nesta fase.

Requisitos antes de implementar o servidor: bind exclusivo a 127.0.0.1, token por sessão gerado pelo desktop (nunca embutido), origem e Host validados, CORS com allowlist exata sem wildcard, WebSocket autenticado antes de aceitar mensagens, envelopes validados, limites de tamanho/frequência e timeout. Não confiar apenas em loopback para autorização. Logs não podem conter tokens. SQLite deve ficar na pasta de dados do usuário, não no repositório.

Inicialização: handshake e verificação de versão antes de anunciar connected. Desconexão: invalidar telemetria, bloquear START/RESUME e solicitar parada. Recursos: fila limitada, frames antigos descartados, unload de modelos, suspensão de serviços ociosos e corte em condição crítica. Todos são contratos futuros, não controles ativos nesta fase.
