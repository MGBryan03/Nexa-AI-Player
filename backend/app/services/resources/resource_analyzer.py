from __future__ import annotations

from dataclasses import dataclass
from app.schemas.hardware import HardwareInfoResponse, HardwareMetricsResponse
from app.schemas.resources import (
    CPUBudgetSnapshot,
    CPUPressureLevel,
    OperationalProfileId,
    PowerAssessmentSnapshot,
    PowerPolicyMode,
    ProfileTargetsConfig,
    RAMBudgetSnapshot,
    ResourceOperationalState,
    ResourcePolicyConfig,
    ThermalAssessmentSnapshot,
    ThermalPolicyState,
    VRAMBudgetSnapshot,
    VRAMPressureLevel,
)
from app.services.resources.cpu_manager import CPUManager
from app.services.resources.gpu_manager import GPUAssessment, GPUManager
from app.services.resources.memory_manager import MemoryManager
from app.services.resources.power_manager import PowerManager
from app.services.resources.profile_manager import clamp_profile
from app.services.resources.thermal_manager import ThermalManager


@dataclass(frozen=True)
class ResourcePressureAnalysis:
    dominant_state: ResourceOperationalState
    target_profile: OperationalProfileId
    emergency_detected: bool
    pressure_detected: bool
    healthy_for_recovery: bool
    restriction_reasons: list[str]
    cpu: CPUBudgetSnapshot
    gpu: GPUAssessment
    ram: RAMBudgetSnapshot
    vram: VRAMBudgetSnapshot
    thermal: ThermalAssessmentSnapshot
    power: PowerAssessmentSnapshot


class ResourceStateAnalyzer:
    """Consolida pressão computacional sem média simples: prevalece o gargalo mais restritivo."""

    def __init__(self) -> None:
        self.cpu_manager = CPUManager()
        self.gpu_manager = GPUManager()
        self.memory_manager = MemoryManager()
        self.thermal_manager = ThermalManager()
        self.power_manager = PowerManager()

    def reset(self) -> None:
        self.cpu_manager.reset()

    def analyze(
        self,
        info: HardwareInfoResponse | None,
        metrics: HardwareMetricsResponse | None,
        policy: ResourcePolicyConfig,
        baseline_profile: OperationalProfileId,
        baseline_cfg: ProfileTargetsConfig,
        allocated_ram_mb: float = 0.0,
        allocated_vram_mb: float = 0.0,
    ) -> ResourcePressureAnalysis:
        cpu = self.cpu_manager.evaluate(info=info, metrics=metrics, profile_cfg=baseline_cfg)
        gpu = self.gpu_manager.evaluate(info=info, metrics=metrics)
        ram = self.memory_manager.evaluate_ram(metrics=metrics, policy=policy, allocated_internal_mb=allocated_ram_mb)
        vram = self.memory_manager.evaluate_vram(metrics=metrics, policy=policy, allocated_internal_vram_mb=allocated_vram_mb)
        thermal = self.thermal_manager.evaluate(metrics=metrics, policy=policy)
        power = self.power_manager.evaluate(metrics=metrics, policy=policy)

        if metrics is None:
            return ResourcePressureAnalysis(
                dominant_state=ResourceOperationalState.INITIALIZING,
                target_profile=OperationalProfileId.LOW,
                emergency_detected=False,
                pressure_detected=False,
                healthy_for_recovery=False,
                restriction_reasons=["Aguardando primeira amostra confiável de telemetria."],
                cpu=cpu,
                gpu=gpu,
                ram=ram,
                vram=vram,
                thermal=thermal,
                power=power,
            )

        reasons: list[str] = []
        severity_rank = 0  # 0=NORMAL, 1=CONSTRAINED, 2=DEGRADED, 3=CRITICAL
        emergency = False
        profile_cap = power.profile_cap

        if metrics.is_stale:
            severity_rank = max(severity_rank, 1)
            profile_cap = clamp_profile(profile_cap, OperationalProfileId.LOW)
            reasons.append("Telemetria desatualizada; política conservadora aplicada.")

        # 1. Memória RAM (restrição crítica para 8 GB)
        if ram.pressure == "critical":
            severity_rank = max(severity_rank, 3)
            emergency = True
            profile_cap = clamp_profile(profile_cap, OperationalProfileId.MINIMAL)
            reasons.append(ram.reason)
        elif ram.pressure == "high":
            severity_rank = max(severity_rank, 2)
            profile_cap = clamp_profile(profile_cap, OperationalProfileId.LOW)
            reasons.append(ram.reason)
        elif ram.pressure == "moderate":
            severity_rank = max(severity_rank, 1)
            profile_cap = clamp_profile(profile_cap, OperationalProfileId.BALANCED)
            reasons.append(ram.reason)

        # 2. CPU (média móvel temporal evita reação a pico isolado)
        if cpu.pressure in (CPUPressureLevel.CRITICAL, CPUPressureLevel.SATURATED):
            severity_rank = max(severity_rank, 3)
            emergency = True
            profile_cap = clamp_profile(profile_cap, OperationalProfileId.MINIMAL)
            reasons.append(cpu.reason)
        elif cpu.pressure == CPUPressureLevel.ELEVATED:
            severity_rank = max(severity_rank, 2)
            profile_cap = clamp_profile(profile_cap, OperationalProfileId.LOW)
            reasons.append(cpu.reason)
        elif cpu.pressure == CPUPressureLevel.MODERATE:
            severity_rank = max(severity_rank, 1)
            profile_cap = clamp_profile(profile_cap, OperationalProfileId.BALANCED)
            reasons.append(cpu.reason)

        # 3. Térmica (sensores confiáveis e throttling real separados)
        if thermal.state in (ThermalPolicyState.CRITICAL, ThermalPolicyState.THROTTLING):
            severity_rank = max(severity_rank, 3)
            emergency = True
            profile_cap = clamp_profile(profile_cap, OperationalProfileId.MINIMAL)
            reasons.append(thermal.reason)
        elif thermal.state == ThermalPolicyState.ELEVATED:
            severity_rank = max(severity_rank, 2)
            profile_cap = clamp_profile(profile_cap, OperationalProfileId.LOW)
            reasons.append(thermal.reason)

        # 4. VRAM dedicada & GPU
        if vram.pressure in (VRAMPressureLevel.CRITICAL, VRAMPressureLevel.EXHAUSTED):
            severity_rank = max(severity_rank, 3)
            emergency = True
            profile_cap = clamp_profile(profile_cap, OperationalProfileId.MINIMAL)
            reasons.append(vram.reason)
        elif vram.pressure == VRAMPressureLevel.ELEVATED:
            severity_rank = max(severity_rank, 2)
            profile_cap = clamp_profile(profile_cap, OperationalProfileId.LOW)
            reasons.append(vram.reason)
        elif vram.pressure in (VRAMPressureLevel.MODERATE, VRAMPressureLevel.UNKNOWN) or gpu.conservative_required:
            severity_rank = max(severity_rank, 1)
            profile_cap = clamp_profile(profile_cap, OperationalProfileId.BALANCED)
            reasons.append(vram.reason if vram.pressure != VRAMPressureLevel.NORMAL else gpu.reason)

        # 5. Energia (bateria crítica / baixa)
        if power.mode == PowerPolicyMode.BATTERY_CRITICAL_SUSPEND:
            severity_rank = max(severity_rank, 3)
            emergency = True
            profile_cap = clamp_profile(profile_cap, OperationalProfileId.MINIMAL)
            reasons.append(power.reason)
        elif power.mode in (PowerPolicyMode.BATTERY_ECO, PowerPolicyMode.BATTERY_REDUCED):
            severity_rank = max(severity_rank, 1)
            reasons.append(power.reason)

        state_map = {
            0: ResourceOperationalState.NORMAL,
            1: ResourceOperationalState.CONSTRAINED,
            2: ResourceOperationalState.DEGRADED,
            3: ResourceOperationalState.CRITICAL,
        }
        dominant_state = state_map[severity_rank]
        target_profile = clamp_profile(baseline_profile, profile_cap)

        healthy_for_recovery = (
            not metrics.is_stale
            and not emergency
            and cpu.moving_average_percent <= policy.hysteresis.cpu_recover_threshold_percent
            and ram.usage_percent <= policy.hysteresis.ram_recover_threshold_percent
            and ram.can_allocate_heavy
            and thermal.state in (ThermalPolicyState.NORMAL, ThermalPolicyState.UNKNOWN)
            and not thermal.throttling_detected
            and vram.pressure in (VRAMPressureLevel.NORMAL, VRAMPressureLevel.UNKNOWN)
            and power.mode not in (PowerPolicyMode.BATTERY_CRITICAL_SUSPEND, PowerPolicyMode.BATTERY_ECO)
        )

        return ResourcePressureAnalysis(
            dominant_state=dominant_state,
            target_profile=target_profile,
            emergency_detected=emergency,
            pressure_detected=severity_rank >= 2,
            healthy_for_recovery=healthy_for_recovery,
            restriction_reasons=reasons,
            cpu=cpu,
            gpu=gpu,
            ram=ram,
            vram=vram,
            thermal=thermal,
            power=power,
        )