import asyncio
import os
import signal
from datetime import datetime, timezone
from typing import Any, Callable
from fastapi import APIRouter, Depends
from pydantic import BaseModel
from app.core.config import settings
from app.core.logger import log_event
from app.core.security import require_session_token
from app.schemas.system import (
    HealthResponse,
    HeartbeatResponse,
    ServiceStatus,
    ServicesSummaryResponse,
    SystemInfoResponse,
    SystemMetricsResponse,
)
from app.services.hardware_monitor import hardware_monitor
from app.services.service_registry import service_registry

router = APIRouter(tags=["Sistema & Monitoramento"], dependencies=[Depends(require_session_token)])

_active_uvicorn_server: Any | None = None
_custom_shutdown_hook: Callable[[], None] | None = None

def register_uvicorn_server(server: Any) -> None:
    global _active_uvicorn_server
    _active_uvicorn_server = server

def set_shutdown_hook_for_tests(hook: Callable[[], None] | None) -> None:
    global _custom_shutdown_hook
    _custom_shutdown_hook = hook

class ShutdownAckResponse(BaseModel):
    status: str
    message: str
    pid: int
    instance_id: str

@router.get("/health", response_model=HealthResponse, summary="Verificação de saúde do backend")
async def get_health() -> HealthResponse:
    summary = service_registry.get_summary()
    has_errors = summary.by_status.get(ServiceStatus.ERROR.value, 0) > 0
    has_degraded = summary.by_status.get(ServiceStatus.DEGRADED.value, 0) > 0

    return HealthResponse(
        status="degraded" if (has_errors or has_degraded) else "healthy",
        version=settings.app_version,
        protocol_version=settings.protocol_version,
        instance_id=hardware_monitor.instance_id,
        pid=os.getpid(),
        environment=settings.environment,
        uptime_seconds=hardware_monitor.uptime_seconds,
        timestamp=datetime.now(timezone.utc),
        services_summary=summary.by_status,
    )



@router.get("/heartbeat", response_model=HeartbeatResponse, summary="Verificação rápida de heartbeat")
async def get_heartbeat() -> HeartbeatResponse:
    return HeartbeatResponse(
        status="alive",
        instance_id=hardware_monitor.instance_id,
        protocol_version=settings.protocol_version,
        pid=os.getpid(),
        timestamp=datetime.now(timezone.utc),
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
    await asyncio.sleep(0.1)
    if _custom_shutdown_hook is not None:
        _custom_shutdown_hook()
        return
    if _active_uvicorn_server is not None:
        _active_uvicorn_server.should_exit = True
        return
    if hasattr(signal, "raise_signal"):
        signal.raise_signal(signal.SIGTERM)

@router.post("/system/shutdown", response_model=ShutdownAckResponse, summary="Solicita encerramento controlado")
async def request_shutdown() -> ShutdownAckResponse:
    log_event("INFO", "main", "remote_shutdown_requested", "Encerramento controlado solicitado via API autenticada.")
    asyncio.create_task(_trigger_graceful_exit())
    return ShutdownAckResponse(
        status="shutting_down",
        message="Encerramento controlado iniciado.",
        pid=os.getpid(),
        instance_id=hardware_monitor.instance_id,
    )
