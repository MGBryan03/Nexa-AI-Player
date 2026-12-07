from __future__ import annotations

from collections import deque
from app.schemas.hardware import HardwareInfoResponse, HardwareMetricsResponse
from app.schemas.resources import CPUBudgetSnapshot, CPUPressureLevel, ProfileTargetsConfig


class CPUManager:
    """Analisa utilização global, processo, núcleos e média móvel temporal sem alterar afinidade ou clocks do SO."""

    def __init__(self, history_window: int = 8) -> None:
        self._samples: deque[float] = deque(maxlen=max(3, history_window))

    def reset(self) -> None:
        self._samples.clear()

    def evaluate(
        self,
        info: HardwareInfoResponse | None,
        metrics: HardwareMetricsResponse | None,
        profile_cfg: ProfileTargetsConfig,
    ) -> CPUBudgetSnapshot:
        logical_cores = info.cpu.logical_cores if info else 2
        physical_cores = info.cpu.physical_cores if info else None

        if metrics is None or metrics.is_stale:
            return CPUBudgetSnapshot(
                logical_cores=logical_cores,
                physical_cores=physical_cores,
                instant_usage_percent=0.0,
                moving_average_percent=0.0,
                process_usage_percent=0.0,
                pressure=CPUPressureLevel.UNKNOWN,
                recommended_max_workers=1,
                throttle_non_essential=True,
                reason="Telemetria de CPU ausente ou desatualizada; política conservadora aplicada.",
            )

        instant = round(float(metrics.cpu.usage_percent), 2)
        self._samples.append(instant)
        moving_avg = round(sum(self._samples) / len(self._samples), 2)
        proc_usage = round(float(getattr(metrics.cpu, "process_percent", 0.0) or 0.0), 2)

        if moving_avg < 50.0:
            pressure = CPUPressureLevel.NORMAL
            worker_cap = profile_cfg.max_workers
            throttle = False
            reason = f"Média móvel de CPU em {moving_avg:.1f}% (< 50%): operação normal."
        elif moving_avg < 70.0:
            pressure = CPUPressureLevel.MODERATE
            worker_cap = max(profile_cfg.min_workers, min(profile_cfg.max_workers, max(1, logical_cores // 2)))
            throttle = False
            reason = f"Pressão moderada de CPU ({moving_avg:.1f}%): workers limitados à faixa do perfil."
        elif moving_avg < 85.0:
            pressure = CPUPressureLevel.ELEVATED
            worker_cap = max(1, min(profile_cfg.min_workers, max(1, logical_cores // 4)))
            throttle = True
            reason = f"Pressão elevada de CPU ({moving_avg:.1f}%): redução de workers e adiamento de tarefas não essenciais."
        elif moving_avg <= 95.0:
            pressure = CPUPressureLevel.CRITICAL
            worker_cap = 1
            throttle = True
            reason = f"Pressão crítica de CPU ({moving_avg:.1f}%): teto de 1 worker e contenção imediata."
        else:
            pressure = CPUPressureLevel.SATURATED
            worker_cap = 1
            throttle = True
            reason = f"CPU saturada ({moving_avg:.1f}% > 95%): suspensão de cargas opcionais."

        hardware_core_limit = max(1, logical_cores - 1) if logical_cores > 1 else 1
        recommended_workers = max(1, min(worker_cap, hardware_core_limit))

        return CPUBudgetSnapshot(
            logical_cores=logical_cores,
            physical_cores=physical_cores,
            instant_usage_percent=instant,
            moving_average_percent=moving_avg,
            process_usage_percent=proc_usage,
            pressure=pressure,
            recommended_max_workers=recommended_workers,
            throttle_non_essential=throttle,
            reason=reason,
        )