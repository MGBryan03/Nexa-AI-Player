# Contratos de integração v1

Nota Fase 02: os serviços de captura/visão/simulação continuam ausentes; DesktopBridge e armazenamento nativo evoluíram conforme `docs/desktop-ipc.md`. A disponibilidade efetiva é obtida pelo diagnóstico IPC, nunca inferida apenas de uma marca Tauri.

Fonte TypeScript: `src/types/contracts.ts`; contratos Python iniciais: `backend/contracts.py`.

Envelope JSON: `{version:1,id,timestamp,type,payload}`. `type` permitido: health, telemetry, error, agent_state. A mensagem externa deve passar por envelopeSchema e pelo schema específico de payload. Não considerar uma mensagem válida como prova de autorização.

| Domínio | Contrato | Estado atual |
|---|---|---|
| Backend | BackendService | Desconectado, sem conexão implementada |
| Captura | CaptureService, CaptureSource | Indisponível; autorização explícita requerida |
| Visão | VisionService, Detection | Não implementado |
| Agentes | AgentService, máquina de estados | Máquina real local; motor ausente |
| Simulação | SimulationService | Não implementado |
| Treinamento | TrainingService | Não implementado |
| Recursos | ResourceController, Telemetry | Contratos; sem medições reais |
| Armazenamento | LocalStorageService | Helpers locais reais; SQLite futuro |
| Desktop | DesktopBridge | Detecta web/Tauri; capacidades nativas falsas |

Telemetria ausente usa null, nunca zero para representar uso real. Capacidade de GPU é desconhecida até verificação local. Meta de FPS não é FPS medido. Eventos da interface são reais e limitados aos 200 mais recentes por sessão.

Estados: IDLE → INITIALIZING → READY → RUNNING ⇄ PAUSED → STOPPING → IDLE; FAIL → ERROR; EMERGENCY → EMERGENCY_STOP. RESET retorna a IDLE sem executar. START/RESUME exigem modo simulation/autonomous e simulador disponível. API de cadastro força IDLE independentemente do estado informado; reidratação também força IDLE.

Autorização de captura: `{granted,grantedAt}` só será aceita junto de fonte específica, validade de sessão e confirmação do serviço nativo. A interface atual não chama CaptureService e não captura aplicações externas.

Adaptadores futuros: OpenCV (frames), ONNX Runtime (inferência), PyTorch (pesos/treino), Gymnasium (reset/step) e Stable-Baselines3 (sessões). Não importar estes pacotes no frontend nem no ambiente SSR.
