from __future__ import annotations

from app.schemas.resources import (
    OperationalProfileId,
    ProfileTargetsConfig,
    ResourcePolicyConfig,
)

PROFILE_ORDER: list[OperationalProfileId] = [
    OperationalProfileId.MINIMAL,
    OperationalProfileId.LOW,
    OperationalProfileId.BALANCED,
    OperationalProfileId.HIGH,
    OperationalProfileId.EXTREME,
]


def profile_rank(profile: OperationalProfileId) -> int:
    if profile == OperationalProfileId.CUSTOM:
        return 2
    return PROFILE_ORDER.index(profile)


def clamp_profile(
    candidate: OperationalProfileId,
    max_allowed: OperationalProfileId,
) -> OperationalProfileId:
    if candidate == OperationalProfileId.CUSTOM:
        return OperationalProfileId.CUSTOM
    if max_allowed == OperationalProfileId.CUSTOM:
        return candidate
    if profile_rank(candidate) <= profile_rank(max_allowed):
        return candidate
    return max_allowed


def step_down_profile(current: OperationalProfileId) -> OperationalProfileId:
    if current == OperationalProfileId.CUSTOM:
        return OperationalProfileId.LOW
    idx = profile_rank(current)
    return PROFILE_ORDER[max(0, idx - 1)]


def step_up_profile(
    current: OperationalProfileId,
    target: OperationalProfileId,
) -> OperationalProfileId:
    if current == OperationalProfileId.CUSTOM:
        return OperationalProfileId.CUSTOM
    cur_idx = profile_rank(current)
    tgt_idx = profile_rank(target)
    if cur_idx >= tgt_idx:
        return target
    return PROFILE_ORDER[min(tgt_idx, cur_idx + 1)]


class ProfileManager:
    """Gerencia os 6 perfis operacionais (Minimal, Low, Balanced, High, Extreme, Custom) e seus alvos configuráveis."""

    def list_profiles(
        self,
        policy: ResourcePolicyConfig,
        logical_cores: int = 4,
    ) -> list[ProfileTargetsConfig]:
        core_cap = max(1, logical_cores - 1) if logical_cores > 1 else 1
        custom = policy.custom_profile
        custom_workers = max(1, min(custom.max_workers, core_cap))

        raw_configs = [
            ProfileTargetsConfig(
                profile=OperationalProfileId.MINIMAL,
                label="Minimal",
                description="Preservação máxima de recursos",
                target_fps=10,
                processing_resolution="320 × 320",
                resolution_width=320,
                resolution_height=320,
                min_workers=1,
                max_workers=1,
                experimental=False,
            ),
            ProfileTargetsConfig(
                profile=OperationalProfileId.LOW,
                label="Low",
                description="Computadores com recursos limitados",
                target_fps=15,
                processing_resolution="416 × 416",
                resolution_width=416,
                resolution_height=416,
                min_workers=1,
                max_workers=min(2, core_cap),
                experimental=False,
            ),
            ProfileTargetsConfig(
                profile=OperationalProfileId.BALANCED,
                label="Balanced",
                description="Equilíbrio entre qualidade e desempenho",
                target_fps=30,
                processing_resolution="640 × 640",
                resolution_width=640,
                resolution_height=640,
                min_workers=min(2, core_cap),
                max_workers=min(4, core_cap),
                experimental=False,
            ),
            ProfileTargetsConfig(
                profile=OperationalProfileId.HIGH,
                label="High",
                description="Maior capacidade de processamento",
                target_fps=45,
                processing_resolution="640 × 640",
                resolution_width=640,
                resolution_height=640,
                min_workers=min(4, core_cap),
                max_workers=min(6, core_cap),
                experimental=False,
            ),
            ProfileTargetsConfig(
                profile=OperationalProfileId.EXTREME,
                label="Extreme",
                description="Hardware com ampla disponibilidade (experimental)",
                target_fps=60,
                processing_resolution="960 × 960",
                resolution_width=960,
                resolution_height=960,
                min_workers=min(4, core_cap),
                max_workers=min(8, core_cap),
                experimental=True,
            ),
            ProfileTargetsConfig(
                profile=OperationalProfileId.CUSTOM,
                label="Custom",
                description="Configuração personalizada",
                target_fps=custom.target_fps,
                processing_resolution=f"{custom.resolution_width} × {custom.resolution_height}",
                resolution_width=custom.resolution_width,
                resolution_height=custom.resolution_height,
                min_workers=1,
                max_workers=custom_workers,
                experimental=False,
            ),
        ]
        return raw_configs

    def get_profile_config(
        self,
        profile: OperationalProfileId,
        policy: ResourcePolicyConfig,
        logical_cores: int = 4,
    ) -> ProfileTargetsConfig:
        for item in self.list_profiles(policy=policy, logical_cores=logical_cores):
            if item.profile == profile:
                return item
        return self.list_profiles(policy=policy, logical_cores=logical_cores)[0]

    def baseline_profile_for_hardware_tier(self, hardware_tier: str) -> OperationalProfileId:
        mapping = {
            "Minimal": OperationalProfileId.MINIMAL,
            "Low": OperationalProfileId.LOW,
            "Balanced": OperationalProfileId.BALANCED,
            "High": OperationalProfileId.HIGH,
            "Extreme": OperationalProfileId.HIGH,
        }
        return mapping.get(hardware_tier, OperationalProfileId.BALANCED)