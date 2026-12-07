from __future__ import annotations

from app.schemas.hardware import HardwareMetricsResponse, CapabilityState
from app.schemas.resources import (
    OperationalProfileId,
    PowerAssessmentSnapshot,
    PowerPolicyMode,
    ResourcePolicyConfig,
)


class PowerManager:
    """Políticas de energia para notebooks sem modificar o plano de energia do Windows."""

    def evaluate(
        self,
        metrics: HardwareMetricsResponse | None,
        policy: ResourcePolicyConfig,
    ) -> PowerAssessmentSnapshot:
        if metrics is None or metrics.is_stale or metrics.power.state != CapabilityState.AVAILABLE:
            cap = OperationalProfileId.BALANCED if policy.power.unknown_power_conservative else OperationalProfileId.EXTREME
            return PowerAssessmentSnapshot(
                mode=PowerPolicyMode.CONSERVATIVE_UNKNOWN,
                on_ac_power=None,
                battery_present=None,
                battery_percent=None,
                power_plan=metrics.power.power_plan if metrics else None,
                profile_cap=cap,
                suspend_optional_recommended=False,
                reason="Estado de energia desconhecido ou indisponível; política conservadora aplicada.",
            )

        pwr = metrics.power
        on_ac = pwr.on_ac_power
        bat_pct = float(pwr.battery_percent) if pwr.battery_percent is not None else None

        if on_ac is True or pwr.battery_present is False:
            return PowerAssessmentSnapshot(
                mode=PowerPolicyMode.AC_FULL,
                on_ac_power=on_ac,
                battery_present=pwr.battery_present,
                battery_percent=bat_pct,
                power_plan=pwr.power_plan,
                profile_cap=policy.power.on_ac_profile_cap,
                suspend_optional_recommended=False,
                reason="Conectado à tomada (AC): teto definido conforme recursos disponíveis.",
            )

        if bat_pct is None:
            return PowerAssessmentSnapshot(
                mode=PowerPolicyMode.CONSERVATIVE_UNKNOWN,
                on_ac_power=on_ac,
                battery_present=pwr.battery_present,
                battery_percent=None,
                power_plan=pwr.power_plan,
                profile_cap=OperationalProfileId.BALANCED,
                suspend_optional_recommended=False,
                reason="Em bateria sem percentual confiável; teto equilibrado aplicado.",
            )

        if bat_pct < 10.0:
            return PowerAssessmentSnapshot(
                mode=PowerPolicyMode.BATTERY_CRITICAL_SUSPEND,
                on_ac_power=False,
                battery_present=True,
                battery_percent=round(bat_pct, 1),
                power_plan=pwr.power_plan,
                profile_cap=OperationalProfileId.MINIMAL,
                suspend_optional_recommended=policy.power.battery_below_10_suspend_optional,
                reason=f"Bateria crítica ({bat_pct:.0f}% < 10%): suspensão de tarefas pesadas e perfil Minimal.",
            )

        if bat_pct < 20.0:
            return PowerAssessmentSnapshot(
                mode=PowerPolicyMode.BATTERY_ECO,
                on_ac_power=False,
                battery_present=True,
                battery_percent=round(bat_pct, 1),
                power_plan=pwr.power_plan,
                profile_cap=policy.power.battery_below_20_profile_cap,
                suspend_optional_recommended=False,
                reason=f"Bateria baixa ({bat_pct:.0f}% < 20%): perfil econômico ({policy.power.battery_below_20_profile_cap.value}).",
            )

        if bat_pct <= 50.0:
            return PowerAssessmentSnapshot(
                mode=PowerPolicyMode.BATTERY_REDUCED,
                on_ac_power=False,
                battery_present=True,
                battery_percent=round(bat_pct, 1),
                power_plan=pwr.power_plan,
                profile_cap=policy.power.battery_20_to_50_profile_cap,
                suspend_optional_recommended=False,
                reason=f"Bateria moderada ({bat_pct:.0f}% entre 20% e 50%): redução de carga opcional.",
            )

        return PowerAssessmentSnapshot(
            mode=PowerPolicyMode.BATTERY_BALANCED,
            on_ac_power=False,
            battery_present=True,
            battery_percent=round(bat_pct, 1),
            power_plan=pwr.power_plan,
            profile_cap=policy.power.battery_above_50_profile_cap,
            suspend_optional_recommended=False,
            reason=f"Bateria acima de 50% ({bat_pct:.0f}%): operação equilibrada.",
        )