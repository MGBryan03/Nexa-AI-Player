from fastapi import APIRouter, Depends
from app.core.security import require_session_token
from app.schemas.hardware import (
    HardwareCapabilitiesResponse,
    HardwareDiagnosticsResponse,
    HardwareGPUsResponse,
    HardwareInfoResponse,
    HardwareMetricsResponse,
    HardwareRefreshResponse,
)
from app.services.hardware_monitor import hardware_monitor

router = APIRouter(
    prefix="/hardware",
    tags=["Hardware & Telemetria Avançada"],
    dependencies=[Depends(require_session_token)],
)

@router.get("/info", response_model=HardwareInfoResponse, summary="Inventário estático de hardware descoberto")
async def get_hardware_info() -> HardwareInfoResponse:
    return hardware_monitor.get_hardware_info()

@router.get("/capabilities", response_model=HardwareCapabilitiesResponse, summary="Registro explícito de capacidades de hardware")
async def get_hardware_capabilities() -> HardwareCapabilitiesResponse:
    return hardware_monitor.get_capabilities()

@router.get("/metrics", response_model=HardwareMetricsResponse, summary="Telemetria dinâmica consolidada de hardware")
async def get_hardware_metrics() -> HardwareMetricsResponse:
    return await hardware_monitor.get_hardware_metrics()

@router.get("/gpus", response_model=HardwareGPUsResponse, summary="Detalhes e telemetria por adaptador gráfico")
async def get_hardware_gpus() -> HardwareGPUsResponse:
    return await hardware_monitor.get_hardware_gpus()

@router.get("/diagnostics", response_model=HardwareDiagnosticsResponse, summary="Diagnóstico técnico de provedores, CUDA e sensores")
async def get_hardware_diagnostics() -> HardwareDiagnosticsResponse:
    return await hardware_monitor.get_hardware_diagnostics()

@router.post("/refresh", response_model=HardwareRefreshResponse, summary="Reexecuta descoberta estática de hardware")
async def post_hardware_refresh() -> HardwareRefreshResponse:
    return await hardware_monitor.refresh_hardware()
