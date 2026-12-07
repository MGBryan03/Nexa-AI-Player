from __future__ import annotations

from dataclasses import dataclass
from typing import Protocol
from app.schemas.resources import (
    DecisionOutcomeStatus,
    OperationalProfileId,
    ProfileSelectionMode,
    ResourceOperationalState,
    ResourcePolicyConfig,
)
from app.services.resources.decision_engine import ResourceDecisionEngine
from app.services.resources.profile_manager import (
    clamp_profile,
    profile_rank,
    step_down_profile,
    step_up_profile,
)
from app.services.resources.resource_analyzer import ResourcePressureAnalysis


class MonotonicClock(Protocol):
    def __call__(self) -> float: ...


@dataclass
class ControllerTransitionResult:
    state: ResourceOperationalState
    recommended_profile: OperationalProfileId
    effective_profile: OperationalProfileId
    optional_workloads_paused: bool
    hysteresis_active_hold: bool


class AdaptiveResourceController:
    """Combina restrições, aplica histerese monotônica e evita oscilações entre perfis."""

    def __init__(self, clock: MonotonicClock) -> None:
        self._clock = clock
        self._state: ResourceOperationalState = ResourceOperationalState.INITIALIZING
        self._effective_profile: OperationalProfileId = OperationalProfileId.BALANCED
        self._recommended_profile: OperationalProfileId = OperationalProfileId.BALANCED
        self._manual_paused: bool = False
        self._last_change_ts: float = 0.0
        self._pressure_since_ts: float | None = None
        self._healthy_since_ts: float | None = None

    def reset(self, initial_profile: OperationalProfileId = OperationalProfileId.BALANCED) -> None:
        now = self._clock()
        self._state = ResourceOperationalState.INITIALIZING
        self._effective_profile = initial_profile
        self._recommended_profile = initial_profile
        self._manual_paused = False
        self._last_change_ts = now - 60.0
        self._pressure_since_ts = None
        self._healthy_since_ts = None

    @property
    def state(self) -> ResourceOperationalState:
        return self._state

    @property
    def effective_profile(self) -> OperationalProfileId:
        return self._effective_profile

    @property
    def recommended_profile(self) -> OperationalProfileId:
        return self._recommended_profile

    def set_manual_paused(self, paused: bool) -> None:
        self._manual_paused = paused

    def seconds_since_last_change(self) -> float:
        return round(max(0.0, self._clock() - self._last_change_ts), 3)

    def persistent_pressure_seconds(self) -> float:
        if self._pressure_since_ts is None:
            return 0.0
        return round(max(0.0, self._clock() - self._pressure_since_ts), 3)

    def recovery_stable_seconds(self) -> float:
        if self._healthy_since_ts is None:
            return 0.0
        return round(max(0.0, self._clock() - self._healthy_since_ts), 3)
    def step(
        self,
        analysis: ResourcePressureAnalysis,
        policy: ResourcePolicyConfig,
        baseline_profile: OperationalProfileId,
        decisions: ResourceDecisionEngine,
    ) -> ControllerTransitionResult:
        now = self._clock()
        hyst = policy.hysteresis

        if analysis.dominant_state == ResourceOperationalState.INITIALIZING:
            self._state = ResourceOperationalState.INITIALIZING
            return ControllerTransitionResult(
                state=self._state,
                recommended_profile=self._recommended_profile,
                effective_profile=self._effective_profile,
                optional_workloads_paused=self._manual_paused,
                hysteresis_active_hold=False,
            )

        desired_target = (
            policy.requested_profile
            if policy.selection_mode == ProfileSelectionMode.MANUAL
            else baseline_profile
        )
        safe_target = (
            clamp_profile(desired_target, analysis.target_profile)
            if (policy.selection_mode == ProfileSelectionMode.AUTOMATIC or analysis.emergency_detected or analysis.pressure_detected)
            else desired_target
        )

        self._recommended_profile = safe_target
        previous_profile = self._effective_profile
        previous_state = self._state
        since_change = now - self._last_change_ts
        hold_active = False

        if analysis.pressure_detected or analysis.emergency_detected:
            if self._pressure_since_ts is None:
                self._pressure_since_ts = now
            self._healthy_since_ts = None
        else:
            self._pressure_since_ts = None
            if analysis.healthy_for_recovery:
                if self._healthy_since_ts is None:
                    self._healthy_since_ts = now
            else:
                self._healthy_since_ts = None

        pressure_elapsed = (now - self._pressure_since_ts) if self._pressure_since_ts is not None else 0.0
        healthy_elapsed = (now - self._healthy_since_ts) if self._healthy_since_ts is not None else 0.0

        if analysis.emergency_detected and hyst.immediate_emergency_bypass:
            next_profile = clamp_profile(self._effective_profile, analysis.target_profile)
            if next_profile != previous_profile or previous_state != ResourceOperationalState.CRITICAL:
                self._effective_profile = next_profile
                self._last_change_ts = now
                decisions.record(
                    origin="Adaptive Controller",
                    reason=analysis.restriction_reasons[0] if analysis.restriction_reasons else "Condição crítica detectada",
                    previous_profile=previous_profile,
                    recommended_profile=analysis.target_profile,
                    applied_profile=self._effective_profile,
                    outcome=DecisionOutcomeStatus.APPLIED,
                    evidence=analysis.restriction_reasons or ["Limite crítico atingido"],
                    result_summary="Contenção imediata aplicada sem aguardar janela mínima.",
                    recovery_condition=f"Estabilidade por {hyst.recovery_window_seconds:.0f}s",
                )
        elif profile_rank(safe_target) < profile_rank(self._effective_profile):
            if pressure_elapsed >= hyst.persistent_pressure_seconds and since_change >= hyst.min_change_interval_seconds:
                self._effective_profile = step_down_profile(self._effective_profile)
                self._last_change_ts = now
                decisions.record(
                    origin="Adaptive Controller",
                    reason=analysis.restriction_reasons[0] if analysis.restriction_reasons else "Pressão computacional persistente",
                    previous_profile=previous_profile,
                    recommended_profile=safe_target,
                    applied_profile=self._effective_profile,
                    outcome=DecisionOutcomeStatus.APPLIED,
                    evidence=analysis.restriction_reasons or ["Pressão persistente confirmada"],
                    result_summary="Redução gradual de perfil operacional e orçamento interno.",
                    recovery_condition=f"Após janela de estabilidade ({hyst.recovery_window_seconds:.0f}s)",
                )
            else:
                hold_active = True
        elif profile_rank(safe_target) > profile_rank(self._effective_profile):
            if (
                analysis.healthy_for_recovery
                and healthy_elapsed >= hyst.recovery_window_seconds
                and since_change >= hyst.min_change_interval_seconds
            ):
                self._effective_profile = step_up_profile(self._effective_profile, safe_target)
                self._last_change_ts = now
                decisions.record(
                    origin="Adaptive Controller",
                    reason="Janela de estabilidade térmica e computacional concluída",
                    previous_profile=previous_profile,
                    recommended_profile=safe_target,
                    applied_profile=self._effective_profile,
                    outcome=DecisionOutcomeStatus.APPLIED,
                    evidence=[f"Métricas abaixo dos limites de recuperação por {healthy_elapsed:.1f}s"],
                    result_summary="Elevação gradual de um nível no perfil operacional.",
                    recovery_condition="Monitoramento contínuo",
                )
            else:
                hold_active = True

        optional_paused = (
            self._manual_paused
            or analysis.power.suspend_optional_recommended
            or analysis.dominant_state == ResourceOperationalState.CRITICAL
        )

        if self._manual_paused:
            self._state = ResourceOperationalState.PAUSED
        elif analysis.dominant_state == ResourceOperationalState.CRITICAL:
            self._state = ResourceOperationalState.CRITICAL
        elif analysis.dominant_state == ResourceOperationalState.DEGRADED:
            self._state = ResourceOperationalState.DEGRADED
        elif profile_rank(self._effective_profile) < profile_rank(safe_target) and analysis.healthy_for_recovery:
            self._state = ResourceOperationalState.RECOVERING
        elif analysis.dominant_state == ResourceOperationalState.CONSTRAINED:
            self._state = ResourceOperationalState.CONSTRAINED
        else:
            self._state = ResourceOperationalState.NORMAL

        return ControllerTransitionResult(
            state=self._state,
            recommended_profile=self._recommended_profile,
            effective_profile=self._effective_profile,
            optional_workloads_paused=optional_paused,
            hysteresis_active_hold=hold_active,
        )