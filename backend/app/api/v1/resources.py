from __future__ import annotations

from fastapi import APIRouter, Query
from app.schemas.resources import (
    ProfileSelectRequest,
    ResourceBudgetResponse,
    ResourceDecisionsResponse,
    ResourceDiagnosticsResponse,
    ResourcePolicyConfig,
    ResourcePolicyUpdateRequest,
    ResourceProfilesResponse,
    ResourceStatusResponse,
    ResourceWorkloadsResponse,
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