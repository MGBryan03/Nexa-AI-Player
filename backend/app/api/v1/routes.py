import asyncio
import os
import signal
from datetime import datetime, timezone
from fastapi import APIRouter, Depends
from pydantic import BaseModel
from app.core.config import settings
from app.core.logger import log_event
from app.core.security import require_session_token
from app.schemas.system import (
    HealthResponse,
    ServiceStatus,
    ServicesSummaryResponse,
    SystemInfoResponse,
    SystemMetricsResponse,
)
from app.services.hardware_monitor import hardware_monitor
from app.services.service_registry import service_registry

router = APIRouter(tags=["Sistema & Monitoramento"], dependencies=[Depends(require_session_token)])

class ShutdownAckResponse(BaseModel):
    status: str
    message: str
    pid: int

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

async def _trigger_graceful_exit() -> None:
    await asyncio.sleep(0.15)
    os.kill(os.getpid(), signal.SIGINT)

@router.post("/system/shutdown", response_model=ShutdownAckResponse, summary="Solicita encerramento controlado")
async def request_shutdown() -> ShutdownAckResponse:
    log_event("INFO", "main", "remote_shutdown_requested", "Encerramento controlado solicitado via API autenticada.")
    asyncio.create_task(_trigger_graceful_exit())
    return ShutdownAckResponse(
        status="shutting_down",
        message="Encerramento controlado iniciado.",
        pid=os.getpid(),
    )
