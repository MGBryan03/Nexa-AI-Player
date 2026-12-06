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
        definitions = [
            ("backend", "Núcleo Backend FastAPI", ServiceStatus.INITIALIZING, True, "Fase 03", "Servidor local ASGI"),
            (
                "hardware_monitoring",
                "Monitoramento de Hardware",
                ServiceStatus.AVAILABLE if settings.enable_hardware_monitoring else ServiceStatus.DISABLED,
                settings.enable_hardware_monitoring,
                "Fase 03",
                "Coleta real de CPU, RAM, SO e Processo via psutil",
            ),
            ("visual_capture", "Captura Visual", ServiceStatus.NOT_IMPLEMENTED, settings.enable_visual_capture, "Fase 07", "Captura de janela/tela ainda não implementada"),
            ("computer_vision", "Visão Computacional", ServiceStatus.NOT_IMPLEMENTED, settings.enable_computer_vision, "Fase 11", "Pipeline OpenCV/YOLO ainda não implementado"),
            ("simulation", "Simulador Estratégico", ServiceStatus.NOT_IMPLEMENTED, settings.enable_simulation, "Fase 17", "Ambiente de simulação ainda não implementado"),
            ("training", "Motor de Treinamento", ServiceStatus.NOT_IMPLEMENTED, settings.enable_training, "Fase 23", "Treinamento local ainda não implementado"),
            ("agents", "Agentes Inteligentes", ServiceStatus.NOT_IMPLEMENTED, settings.enable_agents, "Fase 25", "Orquestração de agentes ainda não implementada"),
            ("models_manager", "Gerenciamento de Modelos", ServiceStatus.NOT_IMPLEMENTED, settings.enable_models_manager, "Fase 24", "Registro local de pesos ainda não implementado"),
            ("database", "Banco de Dados Local", ServiceStatus.NOT_IMPLEMENTED, settings.enable_database, "Fase 04", "Persistência SQLite operacional planejada para Fase 04"),
            ("telemetry", "Telemetria Estruturada", ServiceStatus.NOT_IMPLEMENTED, settings.enable_telemetry, "Fase 06", "Histórico contínuo de telemetria planejado para Fase 06"),
        ]

        self._services = {
            name: ServiceInfo(
                name=name,
                display_name=display_name,
                status=status,
                enabled=enabled,
                phase_target=phase,
                details=details,
                updated_at=now,
            )
            for name, display_name, status, enabled, phase, details in definitions
        }

    def set_status(self, name: str, status: ServiceStatus, details: str | None = None) -> ServiceInfo:
        if name not in self._services:
            raise KeyError(f"Serviço desconhecido: {name}")

        current = self._services[name]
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
            f"Serviço '{name}' atualizado para {status.value}",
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

