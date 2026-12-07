from datetime import datetime, timezone
from app.core.config import settings
from app.core.logger import log_event
from app.schemas.system import ServiceInfo, ServiceStatus, ServicesSummaryResponse

class ServiceRegistry:
    def __init__(self) -> None:
        self._services: dict[str, ServiceInfo] = {}
        self.reset()

    def reset(self) -> None:
        now = datetime.now(timezone.utc)
        # Tuple: (name, display_name, implemented, flag_enabled, phase_target, details)
        definitions: list[tuple[str, str, bool, bool, str, str]] = [
            ("backend", "NÃºcleo Backend FastAPI", True, True, "Fase 03", "Servidor local ASGI inicializando"),
            (
                "hardware_monitoring",
                "Monitoramento de Hardware",
                True,
                settings.enable_hardware_monitoring,
                "Fase 03",
                "Coleta periÃ³dica de CPU, RAM, SO e Processo via psutil",
            ),
            ("resources", "Gerenciamento de Recursos", True, True, "Fase 06", "Orçamentos adaptativos de CPU, RAM, VRAM, energia e temperatura"),
            ("visual_capture", "Captura Visual", False, settings.enable_visual_capture, "Fase 07", "Captura de janela/tela ainda nÃ£o implementada"),
            ("computer_vision", "VisÃ£o Computacional", False, settings.enable_computer_vision, "Fase 11", "Pipeline OpenCV/YOLO ainda nÃ£o implementado"),
            ("simulation", "Simulador EstratÃ©gico", False, settings.enable_simulation, "Fase 17", "Ambiente de simulaÃ§Ã£o ainda nÃ£o implementado"),
            ("training", "Motor de Treinamento", False, settings.enable_training, "Fase 23", "Treinamento local ainda nÃ£o implementado"),
            ("agents", "Agentes Inteligentes", False, settings.enable_agents, "Fase 25", "OrquestraÃ§Ã£o de agentes ainda nÃ£o implementado"),
            ("models_manager", "Gerenciamento de Modelos", False, settings.enable_models_manager, "Fase 24", "Registro local de pesos ainda nÃ£o implementado"),
            ("database", "Banco de Dados Local", False, settings.enable_database, "Fase 04", "PersistÃªncia SQLite operacional planejada para Fase 04"),
            ("telemetry", "Telemetria Estruturada", False, settings.enable_telemetry, "Fase 06", "HistÃ³rico contÃ­nuo de telemetria planejado para Fase 06"),
        ]

        self._services = {}
        for name, display_name, implemented, flag_enabled, phase, details in definitions:
            # Regra 5.7: Funcionalidades futuras permanecem NOT_IMPLEMENTED mesmo que a flag esteja True
            if not implemented:
                initial_status = ServiceStatus.NOT_IMPLEMENTED
                effective_enabled = False
                effective_details = (
                    f"{details} (flag ativa, aguardando implementaÃ§Ã£o na {phase})"
                    if flag_enabled
                    else details
                )
            elif not flag_enabled:
                initial_status = ServiceStatus.DISABLED
                effective_enabled = False
                effective_details = "ServiÃ§o desabilitado via configuraÃ§Ã£o"
            else:
                initial_status = ServiceStatus.INITIALIZING
                effective_enabled = True
                effective_details = details

            self._services[name] = ServiceInfo(
                name=name,
                display_name=display_name,
                status=initial_status,
                implemented=implemented,
                enabled=effective_enabled,
                phase_target=phase,
                details=effective_details,
                updated_at=now,
            )

    def set_status(self, name: str, status: ServiceStatus, details: str | None = None) -> ServiceInfo:
        if name not in self._services:
            raise KeyError(f"ServiÃ§o desconhecido: {name}")

        current = self._services[name]
        if not current.implemented and status not in {ServiceStatus.NOT_IMPLEMENTED, ServiceStatus.DISABLED}:
            raise ValueError(f"ServiÃ§o '{name}' nÃ£o estÃ¡ implementado e nÃ£o pode assumir estado '{status.value}'.")

        if current.status == status and (details is None or current.details == details):
            return current

        updated = current.model_copy(
            update={
                "status": status,
                "details": details if details is not None else current.details,
                "updated_at": datetime.now(timezone.utc),
            }
        )
        self._services[name] = updated
        log_event(
            "INFO",
            "service_registry",
            "service_status_changed",
            f"ServiÃ§o '{name}' atualizado para {status.value}",
            data={"service": name, "status": status.value},
        )
        return updated

    def get(self, name: str) -> ServiceInfo | None:
        return self._services.get(name)

    def get_summary(self) -> ServicesSummaryResponse:
        services_list = list(self._services.values())
        by_status: dict[str, int] = {}
        for svc in services_list:
            by_status[svc.status.value] = by_status.get(svc.status.value, 0) + 1

        return ServicesSummaryResponse(
            total=len(services_list),
            by_status=by_status,
            services=services_list,
        )

service_registry = ServiceRegistry()
