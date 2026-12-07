from __future__ import annotations

from datetime import datetime, timezone
from app.schemas.resources import (
    CPUBudgetSnapshot,
    OperationalProfileId,
    ProfileTargetsConfig,
    RAMBudgetSnapshot,
    ResourceBudgetResponse,
    ResourceOperationalState,
    VRAMBudgetSnapshot,
)


class ResourceBudgetCoordinator:
    """Consolida os orçamentos de CPU, RAM e VRAM sob o perfil efetivo e restrições reais."""

    def build_budget(
        self,
        operational_state: ResourceOperationalState,
        effective_profile: OperationalProfileId,
        profile_cfg: ProfileTargetsConfig,
        cpu: CPUBudgetSnapshot,
        ram: RAMBudgetSnapshot,
        vram: VRAMBudgetSnapshot,
        optional_workloads_paused: bool,
    ) -> ResourceBudgetResponse:
        allowed_workers = max(1, min(profile_cfg.max_workers, cpu.recommended_max_workers))
        if operational_state in (ResourceOperationalState.CRITICAL, ResourceOperationalState.PAUSED) or not ram.can_allocate_heavy:
            allowed_workers = 1

        target_fps = profile_cfg.target_fps
        if operational_state == ResourceOperationalState.CRITICAL:
            target_fps = min(target_fps, 10)
        elif operational_state == ResourceOperationalState.DEGRADED:
            target_fps = min(target_fps, 15)
        elif operational_state == ResourceOperationalState.CONSTRAINED:
            target_fps = min(target_fps, 30)

        return ResourceBudgetResponse(
            timestamp=datetime.now(timezone.utc).isoformat(),
            operational_state=operational_state,
            effective_profile=effective_profile,
            cpu=cpu,
            ram=ram,
            vram=vram,
            target_fps=target_fps,
            processing_resolution=profile_cfg.processing_resolution,
            allowed_workers=allowed_workers,
            optional_workloads_paused=optional_workloads_paused,
        )