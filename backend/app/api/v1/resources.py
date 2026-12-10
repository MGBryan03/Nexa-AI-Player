from __future__ import annotations

from fastapi import APIRouter, Depends, Query
from app.core.security import require_session_token
from app.schemas.resources import (
    ConsumerModuleEntry,
    ProfileSelectRequest,
    ResourceBudgetResponse,
    ResourceDecisionsResponse,
    ResourceDiagnosticsResponse,
    ResourcePolicyConfig,
    ResourcePolicyUpdateRequest,
    ResourceProfilesResponse,
    ResourceStatusResponse,
    ResourceWorkloadsResponse,
    FloatingOverlayStateRequest,
    VisualCaptureStateRequest,
)
from app.services.resources import resource_manager

router = APIRouter(prefix="/resources", tags=["Resources"])

@router.get("/status", response_model=ResourceStatusResponse)
async def get_resources_status() -> ResourceStatusResponse:
    return await resource_manager.get_status()

@router.get("/budget", response_model=ResourceBudgetResponse)
async def get_resources_budget() -> ResourceBudgetResponse:
    return await resource_manager.get_budget()

@router.get("/profiles", response_model=ResourceProfilesResponse)
async def get_resources_profiles() -> ResourceProfilesResponse:
    return await resource_manager.get_profiles()

@router.post("/profile/select", response_model=ResourceStatusResponse)
async def select_resource_profile(payload: ProfileSelectRequest) -> ResourceStatusResponse:
    return await resource_manager.select_profile(payload)

@router.get("/policies", response_model=ResourcePolicyConfig)
async def get_resource_policies() -> ResourcePolicyConfig:
    return resource_manager.policy

@router.post("/policies", response_model=ResourcePolicyConfig)
async def update_resource_policies(payload: ResourcePolicyUpdateRequest) -> ResourcePolicyConfig:
    return await resource_manager.update_policy(payload)

@router.get("/decisions", response_model=ResourceDecisionsResponse)
async def get_resource_decisions(limit: int = Query(default=100, ge=1, le=500)) -> ResourceDecisionsResponse:
    return await resource_manager.get_decisions(limit=limit)

@router.get("/workloads", response_model=ResourceWorkloadsResponse)
async def get_resource_workloads() -> ResourceWorkloadsResponse:
    return await resource_manager.get_workloads()

@router.post("/pause", response_model=ResourceStatusResponse)
async def pause_optional_workloads() -> ResourceStatusResponse:
    return await resource_manager.pause_optional()

@router.post("/resume", response_model=ResourceStatusResponse)
async def resume_resource_operation() -> ResourceStatusResponse:
    return await resource_manager.resume_operation()

@router.get("/diagnostics", response_model=ResourceDiagnosticsResponse)
async def get_resources_diagnostics() -> ResourceDiagnosticsResponse:
    return await resource_manager.get_diagnostics()

@router.post(
    "/consumers/visual_capture/state",
    response_model=ConsumerModuleEntry,
    dependencies=[Depends(require_session_token)],
)
async def update_visual_capture_state(payload: VisualCaptureStateRequest) -> ConsumerModuleEntry:
    """Atualiza o estado do consumidor ``visual_capture`` no Resource
    Registry (Fase 08.1, item 11).

    Chamado pelo hook do frontend quando o estado da sessão de captura
    muda. Estado inválido retorna 422 (validação Pydantic); sem o token
    de sessão local (``X-Nexa-Token``) retorna 401.
    """
    return await resource_manager.update_visual_capture(
        state=payload.state.value,
        ram_mb=payload.ram_mb,
        vram_mb=payload.vram_mb,
        session_id=payload.session_id,
        # Fase 08.3 (item 10): VRAM estimada (nunca 0 como "sem consumo")
        # e geração da sessão (descarte de transição atrasada).
        vram_estimated=payload.vram_estimated,
        session_generation=payload.session_generation,
    )


@router.post(
    "/consumers/floating_overlay/state",
    response_model=ConsumerModuleEntry,
    dependencies=[Depends(require_session_token)],
)
async def update_floating_overlay_state(payload: FloatingOverlayStateRequest) -> ConsumerModuleEntry:
    """Atualiza o estado do consumidor ``floating_overlay`` (P3) no Resource
    Registry (Fase 09.2, §8).

    Chamado pelo frontend quando o estado da sessão de overlay muda. As
    regras são as mesmas da captura (admissão desde INITIALIZING,
    retenção em SUSPENDED, liberação em ENDED, descarte de transições
    atrasadas, revisão monotônica da concessão), com rastreador próprio:
    a concessão da captura NUNCA financia o overlay. Estado inválido
    retorna 422 (validação Pydantic); sem o token de sessão local
    (``X-Nexa-Token``) retorna 401.
    """
    return await resource_manager.update_floating_overlay(
        state=payload.state.value,
        ram_mb=payload.ram_mb,
        vram_mb=payload.vram_mb,
        session_id=payload.session_id,
        vram_estimated=payload.vram_estimated,
        session_generation=payload.session_generation,
    )