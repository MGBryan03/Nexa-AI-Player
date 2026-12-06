from datetime import datetime, timezone
from fastapi import APIRouter
from app.core.config import settings
from app.schemas.system import (
    HealthResponse,
    ServiceStatus,
    ServicesSummaryResponse,
    SystemInfoResponse,
    SystemMetricsResponse,
)
from app.services.hardware_monitor import hardware_monitor
from app.services.service_registry import service_registry

router = APIRouter(tags=["Sistema & Monitoramento"])


@router.get("/health", response_model=HealthResponse, summary="Verificação de saúde do backend")
async def get_health() -> HealthResponse:
    summary = service_registry.get_summary()
    has_errors = summary.by_status.get(ServiceStatus.ERROR.value, 0) > 0
    has_degraded = summary.by_status.get(ServiceStatus.DEGRADED.value, 0) > 0

    return HealthResponse(
        status="degraded" if (has_errors or has_degraded) else "healthy",
        version=settings.app_version,
        environment=settings.environment,
        uptime_seconds=hardware_monitor.uptime_seconds,
        timestamp=datetime.now(timezone.utc),
        services_summary=summary.by_status,
    )


@router.get("/system/info", response_model=SystemInfoResponse, summary="Informações estáticas do sistema")
async def get_system_info() -> SystemInfoResponse:
    return hardware_monitor.get_system_info()


@router.get("/system/metrics", response_model=SystemMetricsResponse, summary="Métricas reais de hardware em cache")
async def get_system_metrics() -> SystemMetricsResponse:
    return await hardware_monitor.get_system_metrics()


@router.get("/services", response_model=ServicesSummaryResponse, summary="Estado dos serviços internos")
async def get_services() -> ServicesSummaryResponse:
    return service_registry.get_summary()
