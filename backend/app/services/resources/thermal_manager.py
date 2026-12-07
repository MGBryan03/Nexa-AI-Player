from __future__ import annotations

from app.schemas.hardware import HardwareMetricsResponse, CapabilityState
from app.schemas.resources import (
    ResourcePolicyConfig,
    ThermalAssessmentSnapshot,
    ThermalPolicyState,
)


class ThermalManager:
    """Avalia exclusivamente sensores confiáveis, diferenciando temperatura elevada de throttling real."""

    def evaluate(
        self,
        metrics: HardwareMetricsResponse | None,
        policy: ResourcePolicyConfig,
    ) -> ThermalAssessmentSnapshot:
        if metrics is None or metrics.is_stale:
            return ThermalAssessmentSnapshot(
                state=ThermalPolicyState.UNKNOWN,
                reliable_sensors_count=0,
                highest_celsius=None,
                highest_component=None,
                throttling_detected=False,
                is_stale=True,
                recommended_action="Aplicar política conservadora",
                reason="Telemetria térmica indisponível ou desatualizada; nenhum valor inventado.",
            )

        reliable_readings: list[tuple[str, float]] = []
        throttling_detected = False

        for gpu in metrics.gpus:
            if gpu.throttling:
                throttling_detected = True
            if (
                gpu.state == CapabilityState.AVAILABLE
                and gpu.temperature_celsius is not None
                and 0.0 < float(gpu.temperature_celsius) < 130.0
            ):
                reliable_readings.append((f"GPU ({gpu.name})", float(gpu.temperature_celsius)))

        for sensor in metrics.thermal.sensors:
            if (
                sensor.state == CapabilityState.AVAILABLE
                and sensor.temperature_celsius is not None
                and 0.0 < float(sensor.temperature_celsius) < 130.0
            ):
                reliable_readings.append((sensor.label or sensor.sensor_id, float(sensor.temperature_celsius)))

        if not reliable_readings and not throttling_detected:
            return ThermalAssessmentSnapshot(
                state=ThermalPolicyState.UNKNOWN,
                reliable_sensors_count=0,
                highest_celsius=None,
                highest_component=None,
                throttling_detected=False,
                is_stale=False,
                recommended_action="Manter perfil atual com monitoramento conservador",
                reason="Nenhum sensor térmico confiável identificado pelo SO/NVML; dados não inventados.",
            )

        highest_comp: str | None = None
        highest_temp: float | None = None
        if reliable_readings:
            highest_comp, highest_temp = max(reliable_readings, key=lambda item: item[1])
            highest_temp = round(highest_temp, 1)

        is_gpu = bool(highest_comp and highest_comp.startswith("GPU"))
        elevated_limit = policy.thermal.gpu_elevated_celsius if is_gpu else policy.thermal.cpu_elevated_celsius
        critical_limit = policy.thermal.gpu_critical_celsius if is_gpu else policy.thermal.cpu_critical_celsius

        if throttling_detected:
            state = ThermalPolicyState.THROTTLING
            action = "Reduzir carga imediatamente"
            reason = f"Throttling térmico ou energético detectado ({highest_comp or 'dispositivo'})."
        elif highest_temp is not None and highest_temp >= critical_limit:
            state = ThermalPolicyState.CRITICAL
            action = "Reduzir perfil operacional para contenção térmica"
            reason = f"Temperatura crítica em {highest_comp}: {highest_temp:.1f} °C (>= {critical_limit:.0f} °C)."
        elif highest_temp is not None and highest_temp >= elevated_limit:
            state = ThermalPolicyState.ELEVATED
            action = "Redução controlada de carga opcional"
            reason = f"Temperatura elevada em {highest_comp}: {highest_temp:.1f} °C (>= {elevated_limit:.0f} °C), sem throttling."
        else:
            state = ThermalPolicyState.NORMAL
            action = "Manter o perfil operacional atual"
            reason = f"Sensores confiáveis dentro da faixa normal ({highest_temp:.1f} °C em {highest_comp})."

        return ThermalAssessmentSnapshot(
            state=state,
            reliable_sensors_count=len(reliable_readings),
            highest_celsius=highest_temp,
            highest_component=highest_comp,
            throttling_detected=throttling_detected,
            is_stale=False,
            recommended_action=action,
            reason=reason,
        )