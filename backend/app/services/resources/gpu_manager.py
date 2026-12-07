from __future__ import annotations

from dataclasses import dataclass
from app.schemas.hardware import HardwareInfoResponse, HardwareMetricsResponse, CapabilityState


@dataclass(frozen=True)
class GPUAssessment:
    nvml_available: bool
    dedicated_gpu_present: bool
    adapter_name: str | None
    utilization_percent: float | None
    throttling: bool
    throttle_reasons: list[str]
    conservative_required: bool
    reason: str


class GPUManager:
    """Avalia GPU dedicada e disponibilidade NVML sem realizar overclock, undervolt ou alterações de driver."""

    def evaluate(
        self,
        info: HardwareInfoResponse | None,
        metrics: HardwareMetricsResponse | None,
    ) -> GPUAssessment:
        nvml_ok = bool(info and info.cuda.nvml_operational)
        if metrics is None or metrics.is_stale or not metrics.gpus:
            return GPUAssessment(
                nvml_available=nvml_ok,
                dedicated_gpu_present=False,
                adapter_name=None,
                utilization_percent=None,
                throttling=False,
                throttle_reasons=[],
                conservative_required=True,
                reason="Telemetria de GPU indisponível ou desatualizada; política conservadora aplicada.",
            )

        primary = next((g for g in metrics.gpus if g.adapter_id == metrics.primary_gpu_id), metrics.gpus[0])
        is_dedicated = primary.adapter_type in ("dedicated", getattr(primary.adapter_type, "value", None)) and str(getattr(primary.adapter_type, "value", primary.adapter_type)) == "dedicated"

        if primary.state != CapabilityState.AVAILABLE or not is_dedicated:
            return GPUAssessment(
                nvml_available=nvml_ok,
                dedicated_gpu_present=is_dedicated,
                adapter_name=primary.name,
                utilization_percent=primary.gpu_utilization_percent,
                throttling=bool(primary.throttling),
                throttle_reasons=list(primary.throttle_reasons),
                conservative_required=True,
                reason=primary.state_reason or "NVML ou métricas dedicadas indisponíveis; operação conservadora em CPU/GPU.",
            )

        if primary.throttling:
            return GPUAssessment(
                nvml_available=nvml_ok,
                dedicated_gpu_present=True,
                adapter_name=primary.name,
                utilization_percent=primary.gpu_utilization_percent,
                throttling=True,
                throttle_reasons=list(primary.throttle_reasons),
                conservative_required=True,
                reason=f"Throttling real detectado na GPU {primary.name}: {', '.join(primary.throttle_reasons) or 'limitação de clock'}.",
            )

        util = primary.gpu_utilization_percent
        if util is not None and util >= 85.0:
            return GPUAssessment(
                nvml_available=nvml_ok,
                dedicated_gpu_present=True,
                adapter_name=primary.name,
                utilization_percent=util,
                throttling=False,
                throttle_reasons=[],
                conservative_required=True,
                reason=f"Utilização elevada na GPU {primary.name} ({util:.1f}%).",
            )

        return GPUAssessment(
            nvml_available=nvml_ok,
            dedicated_gpu_present=True,
            adapter_name=primary.name,
            utilization_percent=util,
            throttling=False,
            throttle_reasons=[],
            conservative_required=False,
            reason=f"GPU {primary.name} operacional via {primary.provider}.",
        )