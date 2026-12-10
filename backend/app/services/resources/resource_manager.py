from __future__ import annotations

import asyncio
from collections import deque
import contextlib
from dataclasses import dataclass
from datetime import datetime, timezone
import time
from typing import Protocol
from app.core.config import settings
from app.core.logger import log_event
from app.schemas.hardware import HardwareInfoResponse, HardwareMetricsResponse
from app.schemas.resources import (
    ConsumerModuleEntry,
    DecisionOutcomeStatus,
    ProfileSelectionMode,
    ProfileSelectRequest,
    ResourceBudgetResponse,
    ResourceDecisionsResponse,
    ResourceDiagnosticsResponse,
    ResourcePolicyConfig,
    ResourcePolicyUpdateRequest,
    ResourceProfilesResponse,
    ResourceStatusResponse,
    ResourceStreamSummary,
    ResourceWorkloadsResponse,
    VisualCaptureState,
)
from app.schemas.system import ServiceStatus
from app.services.hardware_monitor import hardware_monitor
from app.services.resources.adaptive_controller import AdaptiveResourceController
from app.services.resources.decision_engine import ResourceDecisionEngine
from app.services.resources.profile_manager import ProfileManager, clamp_profile
from app.services.resources.resource_analyzer import ResourcePressureAnalysis, ResourceStateAnalyzer
from app.services.resources.resource_budget import ResourceBudgetCoordinator
from app.services.resources.resource_registry import ResourceRegistry
from app.services.resources.workload_scheduler import WorkloadScheduler
from app.services.service_registry import service_registry


class ClockProvider(Protocol):
    def __call__(self) -> float: ...


class MetricsSourceProvider(Protocol):
    def get_hardware_info(self) -> HardwareInfoResponse: ...
    async def get_hardware_metrics(self) -> HardwareMetricsResponse: ...


@dataclass
class _ConsumerGrantTracker:
    """Estado de concessão de um consumidor negociado (Fase 09.2, §8).

    Espelha, por consumidor, o que antes existia só para o
    ``visual_capture`` como campos soltos no motor: a sessão que originou
    a transição corrente, a geração aceita por último (marca d'água
    contra transições atrasadas), se a VRAM registrada é estimativa
    (não medida) e a revisão monotônica da concessão cunhada aqui
    (0 = nenhuma concessão cunhada ainda).
    """

    session_id: str | None = None
    session_generation: int | None = None
    vram_estimated: bool = False
    budget_revision: int = 0


class ResourceManagementEngine:
    """Orquestrador central de recursos locais (Fase 06 - v0.6.2; contrato v0.8.0 na Fase 08)."""

    def __init__(
        self,
        clock: ClockProvider | None = None,
        metrics_provider: MetricsSourceProvider | None = None,
    ) -> None:
        self._clock: ClockProvider = clock or time.monotonic
        self._metrics_provider: MetricsSourceProvider = metrics_provider or hardware_monitor
        self._policy = ResourcePolicyConfig(
            hysteresis={
                "evaluation_interval_seconds": settings.resource_evaluation_interval_seconds,
            }
        )
        self._analyzer = ResourceStateAnalyzer()
        self._profile_manager = ProfileManager()
        self._budget_coordinator = ResourceBudgetCoordinator()
        self._decisions = ResourceDecisionEngine(max_history=self._policy.max_decision_history)
        self._registry = ResourceRegistry()
        self._scheduler = WorkloadScheduler(
            max_queue_size=self._policy.max_scheduler_queue_size,
            max_concurrency=2,
            clock=self._clock,
        )
        self._controller = AdaptiveResourceController(clock=self._clock)
        self._last_analysis: ResourcePressureAnalysis | None = None
        self._last_budget: ResourceBudgetResponse | None = None
        # Fase 08.1 (item 11) + Fase 09.2 (§8): rastreadores de concessão
        # dos consumidores negociados — ``visual_capture`` (P2) e
        # ``floating_overlay`` (P3). Cada um tem sessão, geração, marca
        # de VRAM estimada e revisão próprias; as concessões nunca se
        # misturam (a concessão da captura NÃO financia o overlay).
        self._visual_capture_tracker = _ConsumerGrantTracker()
        self._floating_overlay_tracker = _ConsumerGrantTracker()
        # Fase 08.3 (item 7): indicadores da cadeia de telemetria.
        self._last_evaluation_at: str | None = None
        self._last_hardware_sample_sequence: int | None = None
        self._last_hardware_sample_age_seconds: float | None = None
        self._last_stream_summary_served_at: str | None = None
        self._hardware_tier: str = "Balanced"
        self._eval_durations_ms: deque[float] = deque(maxlen=100)
        self._eval_count: int = 0
        self._running: bool = False
        self._task: asyncio.Task[None] | None = None
        self._lock = asyncio.Lock()

    @property
    def scheduler(self) -> WorkloadScheduler:
        return self._scheduler

    @property
    def registry(self) -> ResourceRegistry:
        return self._registry

    @property
    def policy(self) -> ResourcePolicyConfig:
        return self._policy.model_copy(deep=True)
    async def start(self) -> None:
        if self._running:
            return
        if not settings.enable_resource_management:
            service_registry.set_status("resources", ServiceStatus.DISABLED, "Gerenciamento de recursos desativado")
            return
        self._running = True
        service_registry.set_status("resources", ServiceStatus.INITIALIZING, "Inicializando motor de recursos")
        self._analyzer.reset()
        self._scheduler.initialize()
        self._registry.reset()
        # Fase 07.1 (item 10): o Window Manager (Rust, desktop) é um
        # consumidor efetivo de recursos durante todo o ciclo de vida do
        # app, com prioridade P1, estado operacional e orçamento de 10 MB
        # de RAM (meta do item 25). A suspensão de descobertas opcionais
        # em estado CRÍTICO é aplicada pelo lado Rust; o registro aqui
        # torna o consumidor visível no diagnóstico de recursos.
        self._registry.update_consumer(
            "window_manager",
            implemented=True,
            operational=True,
            state="ACTIVE",
            requested_ram_mb=10.0,
            granted_ram_mb=10.0,
        )
        # Fase 08.1 (item 11): o Capture Manager (Rust, desktop) é um
        # consumidor efetivo de recursos, com prioridade P2, mas o registro
        # nasce INATIVO (operational=False, 0 MB): sem nenhuma sessão de
        # captura ativa não há captura consumindo RAM/VRAM. O registro só
        # passa a ACTIVE quando uma sessão real começa, via
        # ``update_visual_capture`` (endpoint POST
        # /api/v1/resources/consumers/visual_capture/state, chamado pelo
        # hook do frontend quando o estado da sessão muda). O Python nunca
        # faz uma segunda captura independente.
        self._registry.update_consumer(
            "visual_capture",
            implemented=True,
            operational=False,
            state="INACTIVE",
            requested_ram_mb=0.0,
            granted_ram_mb=0.0,
            requested_vram_mb=0.0,
            granted_vram_mb=0.0,
        )
        # Fase 09.2 (§8.1): o consumidor do overlay nasce implementado e
        # INATIVO (operational=False, 0 MB) — o registro só passa a
        # INITIALIZING/ACTIVE quando uma sessão real de overlay negocia,
        # via ``update_floating_overlay`` (endpoint POST
        # /api/v1/resources/consumers/floating_overlay/state).
        self._registry.update_consumer(
            "floating_overlay",
            implemented=True,
            operational=False,
            state="INACTIVE",
            requested_ram_mb=0.0,
            granted_ram_mb=0.0,
            requested_vram_mb=0.0,
            granted_vram_mb=0.0,
        )
        self._decisions.reset(max_history=self._policy.max_decision_history)

        info: HardwareInfoResponse | None = None
        try:
            info = self._metrics_provider.get_hardware_info()
            self._hardware_tier = (info.profile.tier.value if hasattr(info.profile.tier, 'value') else str(info.profile.tier)) if info and info.profile else "Balanced"
        except Exception:
            self._hardware_tier = "Balanced"

        baseline = self._profile_manager.baseline_profile_for_hardware_tier(self._hardware_tier)
        self._controller.reset(initial_profile=baseline)
        await self.evaluate_once()
        service_registry.set_status("resources", ServiceStatus.RUNNING, "Motor adaptativo de recursos operacional")
        self._task = asyncio.create_task(self._run_loop(), name="resource_management_loop")

    async def stop(self) -> None:
        self._running = False
        if self._task is not None:
            self._task.cancel()
            with contextlib.suppress(asyncio.CancelledError):
                await self._task
            self._task = None
        await self._scheduler.shutdown()
        service_registry.set_status("resources", ServiceStatus.STOPPED, "Motor de recursos encerrado de forma controlada")

    async def _run_loop(self) -> None:
        while self._running:
            interval = self._policy.hysteresis.evaluation_interval_seconds
            try:
                await asyncio.sleep(interval)
                if not self._running:
                    break
                await self.evaluate_once()
            except asyncio.CancelledError:
                break
            except Exception as exc:
                log_event("ERROR", "resources", "evaluation_loop_error", f"Erro no loop de recursos: {type(exc).__name__}")

    async def evaluate_once(self) -> ResourceStatusResponse:
        async with self._lock:
            t0 = time.perf_counter()
            info: HardwareInfoResponse | None = None
            metrics: HardwareMetricsResponse | None = None
            try:
                info = self._metrics_provider.get_hardware_info()
                if info and info.profile:
                    self._hardware_tier = info.profile.tier.value if hasattr(info.profile.tier, 'value') else str(info.profile.tier)
            except Exception:
                info = None

            try:
                metrics = await self._metrics_provider.get_hardware_metrics()
            except Exception:
                metrics = None

            logical_cores = info.cpu.logical_cores if info else 4
            baseline = self._profile_manager.baseline_profile_for_hardware_tier(self._hardware_tier)
            target_for_cfg = (
                self._policy.requested_profile
                if self._policy.selection_mode == ProfileSelectionMode.MANUAL
                else baseline
            )
            baseline_cfg = self._profile_manager.get_profile_config(
                profile=target_for_cfg,
                policy=self._policy,
                logical_cores=logical_cores,
            )

            analysis = self._analyzer.analyze(
                info=info,
                metrics=metrics,
                policy=self._policy,
                baseline_profile=baseline,
                baseline_cfg=baseline_cfg,
                allocated_ram_mb=self._registry.total_allocated_ram_mb(),
                allocated_vram_mb=self._registry.total_allocated_vram_mb(),
            )
            transition = self._controller.step(
                analysis=analysis,
                policy=self._policy,
                baseline_profile=baseline,
                decisions=self._decisions,
            )
            eff_cfg = self._profile_manager.get_profile_config(
                profile=transition.effective_profile,
                policy=self._policy,
                logical_cores=logical_cores,
            )
            budget = self._budget_coordinator.build_budget(
                operational_state=transition.state,
                effective_profile=transition.effective_profile,
                profile_cfg=eff_cfg,
                cpu=analysis.cpu,
                ram=analysis.ram,
                vram=analysis.vram,
                optional_workloads_paused=transition.optional_workloads_paused,
            )
            self._scheduler.set_max_concurrency(budget.allowed_workers)
            self._scheduler.update_budget_limits(
                available_ram_budget_mb=budget.ram.nexa_additional_budget_mb,
                available_vram_budget_mb=budget.vram.nexa_additional_budget_mb,
                vram_available=budget.vram.available,
            )
            self._scheduler.set_accepting_optional(not transition.optional_workloads_paused)

            self._last_analysis = analysis
            self._last_budget = budget
            elapsed_ms = round((time.perf_counter() - t0) * 1000.0, 3)
            self._eval_durations_ms.append(elapsed_ms)
            self._eval_count += 1
            # Fase 08.3 (item 7): carimbos da cadeia de telemetria — a
            # amostra de hardware que alimentou esta avaliação e o
            # instante da avaliação. Sem métricas, os campos voltam a
            # None (nunca reaproveitar amostra antiga como fresca).
            if metrics is not None:
                self._last_hardware_sample_sequence = metrics.sample_sequence
                self._last_hardware_sample_age_seconds = metrics.sample_age_seconds
            else:
                self._last_hardware_sample_sequence = None
                self._last_hardware_sample_age_seconds = None
            self._last_evaluation_at = datetime.now(timezone.utc).isoformat()
            return self._build_status_unlocked()
    async def select_profile(self, payload: ProfileSelectRequest) -> ResourceStatusResponse:
        async with self._lock:
            prev_profile = self._controller.effective_profile
            self._policy.selection_mode = payload.mode
            if payload.custom_profile is not None:
                self._policy.custom_profile = payload.custom_profile

            if payload.mode == ProfileSelectionMode.MANUAL and payload.profile is not None:
                self._policy.requested_profile = payload.profile
                target = payload.profile
                if self._last_analysis is not None:
                    safe = clamp_profile(target, self._last_analysis.target_profile)
                    if safe != target:
                        self._decisions.record(
                            origin="Manual Policy Guard",
                            reason=f"Perfil {target.value} excede limite seguro atual",
                            previous_profile=prev_profile,
                            recommended_profile=safe,
                            applied_profile=safe,
                            outcome=DecisionOutcomeStatus.REJECTED,
                            evidence=self._last_analysis.restriction_reasons or ["Restrição de hardware/memória ativa"],
                            result_summary=f"Perfil limitado a {safe.value} para preservar estabilidade do sistema.",
                            recovery_condition="Liberação de recursos ou normalização térmica",
                        )
                    else:
                        self._controller._effective_profile = safe
                        self._controller._last_change_ts = self._clock()
                        self._decisions.record(
                            origin="User Manual Selection",
                            reason=f"Seleção manual do perfil {target.value}",
                            previous_profile=prev_profile,
                            recommended_profile=target,
                            applied_profile=target,
                            outcome=DecisionOutcomeStatus.APPLIED,
                            evidence=["Solicitação explícita do operador"],
                            result_summary=f"Perfil manual {target.value} aplicado.",
                            recovery_condition="Alteração manual ou condição crítica de segurança",
                        )
            else:
                baseline = self._profile_manager.baseline_profile_for_hardware_tier(self._hardware_tier)
                self._policy.requested_profile = baseline
                self._decisions.record(
                    origin="Profile Mode Switch",
                    reason="Modo automático ativado",
                    previous_profile=prev_profile,
                    recommended_profile=baseline,
                    applied_profile=self._controller.effective_profile,
                    outcome=DecisionOutcomeStatus.APPLIED,
                    evidence=[f"Hardware tier {self._hardware_tier}"],
                    result_summary="Controle adaptativo automático assumiu a seleção de perfil.",
                    recovery_condition="Monitoramento contínuo",
                )
        return await self.evaluate_once()

    async def update_policy(self, payload: ResourcePolicyUpdateRequest) -> ResourcePolicyConfig:
        async with self._lock:
            if payload.windows_ram_reserve_mb is not None:
                self._policy.windows_ram_reserve_mb = payload.windows_ram_reserve_mb
            if payload.vram_reserve_mb is not None:
                self._policy.vram_reserve_mb = payload.vram_reserve_mb
            if payload.hysteresis is not None:
                self._policy.hysteresis = payload.hysteresis
            if payload.power is not None:
                self._policy.power = payload.power
            if payload.thermal is not None:
                self._policy.thermal = payload.thermal
            if payload.custom_profile is not None:
                self._policy.custom_profile = payload.custom_profile
        await self.evaluate_once()
        return self.policy

    async def pause_optional(self) -> ResourceStatusResponse:
        async with self._lock:
            prev = self._controller.effective_profile
            self._controller.set_manual_paused(True)
            self._decisions.record(
                origin="Manual Pause Control",
                reason="Pausa manual de cargas opcionais solicitada",
                previous_profile=prev,
                recommended_profile=prev,
                applied_profile=prev,
                outcome=DecisionOutcomeStatus.APPLIED,
                evidence=["Comando POST /api/v1/resources/pause"],
                result_summary="Tarefas opcionais (P3/P4) suspensas; monitoramento e telemetria preservados.",
                recovery_condition="Comando manual de retomada (/resume)",
            )
        return await self.evaluate_once()

    async def resume_operation(self) -> ResourceStatusResponse:
        async with self._lock:
            prev = self._controller.effective_profile
            self._controller.set_manual_paused(False)
            self._decisions.record(
                origin="Manual Resume Control",
                reason="Retomada operacional solicitada",
                previous_profile=prev,
                recommended_profile=self._controller.recommended_profile,
                applied_profile=prev,
                outcome=DecisionOutcomeStatus.APPLIED,
                evidence=["Comando POST /api/v1/resources/resume"],
                result_summary="Operação retomada sob avaliação das condições atuais.",
                recovery_condition="Monitoramento contínuo",
            )
        return await self.evaluate_once()
    @property
    def visual_capture_session_id(self) -> str | None:
        """Sessão de captura visual corrente (None sem sessão ativa)."""
        return self._visual_capture_tracker.session_id

    @property
    def visual_capture_session_generation(self) -> int | None:
        """Geração da sessão de captura aceita por último (Fase 08.3)."""
        return self._visual_capture_tracker.session_generation

    @property
    def visual_capture_vram_estimated(self) -> bool:
        """A VRAM registrada é estimativa (não medida) — Fase 08.3."""
        return self._visual_capture_tracker.vram_estimated

    @property
    def visual_capture_budget_revision(self) -> int:
        """Revisão da concessão de orçamento do ``visual_capture`` (Fase 08.4, item 7.2)."""
        return self._visual_capture_tracker.budget_revision

    @property
    def floating_overlay_session_id(self) -> str | None:
        """Sessão de overlay corrente (None sem sessão ativa) — Fase 09.2 (§8)."""
        return self._floating_overlay_tracker.session_id

    @property
    def floating_overlay_session_generation(self) -> int | None:
        """Geração da sessão de overlay aceita por último — Fase 09.2 (§8)."""
        return self._floating_overlay_tracker.session_generation

    @property
    def floating_overlay_vram_estimated(self) -> bool:
        """A VRAM registrada do overlay é estimativa (não medida) — Fase 09.2 (§8)."""
        return self._floating_overlay_tracker.vram_estimated

    @property
    def floating_overlay_budget_revision(self) -> int:
        """Revisão da concessão de orçamento do ``floating_overlay`` — Fase 09.2 (§8)."""
        return self._floating_overlay_tracker.budget_revision

    def _bump_grant_revision(
        self,
        module_id: str,
        tracker: _ConsumerGrantTracker,
        granted_ram_mb: float,
        granted_vram_mb: float,
        session_id: str | None,
        session_generation: int | None,
    ) -> int:
        """Devolve a revisão da concessão após uma atualização do registro.

        A revisão só avança quando a concessão MUDA (valores concedidos ou
        sessão beneficiada) — um re-informe idêntico mantém a revisão, para
        o frontend não reaplicar o mesmo orçamento e o Rust não receber
        concessões "novas" sem conteúdo novo. Comparação contra a entrada
        corrente do registro e a sessão rastreada.
        """
        current = next(
            c for c in self._registry.list_consumers() if c.module_id == module_id
        )
        changed = (
            round(granted_ram_mb, 2) != round(current.granted_ram_mb, 2)
            or round(granted_vram_mb, 2) != round(current.granted_vram_mb, 2)
            or session_id != tracker.session_id
            or session_generation != tracker.session_generation
        )
        if changed:
            tracker.budget_revision += 1
        return tracker.budget_revision

    def _bump_visual_capture_budget_revision(
        self,
        granted_ram_mb: float,
        granted_vram_mb: float,
        session_id: str | None,
        session_generation: int | None,
    ) -> int:
        """Compatibilidade: revisão da concessão do ``visual_capture``."""
        return self._bump_grant_revision(
            "visual_capture",
            self._visual_capture_tracker,
            granted_ram_mb,
            granted_vram_mb,
            session_id,
            session_generation,
        )

    def _cap_consumer_grant(
        self,
        requested_mb: float,
        current_granted_mb: float,
        total_allocated_mb: float,
        additional_budget_mb: float | None,
    ) -> float:
        """Limita a concessão ao orçamento restante, calculado na hora.

        ``additional_budget_mb`` é o teto do último ``evaluate_once``
        (SO disponível menos reserva); dele desconta-se tudo o que está
        alocado AGORA no registro (totais vivos, que já incluem a
        concessão corrente deste consumidor) e soma-se a concessão
        corrente de volta — ela está sendo substituída, não somada.
        Somar a concessão corrente ao ``remaining`` do último orçamento
        (como antes) superestimava o teto, porque aquele ``remaining``
        foi calculado antes da concessão existir. Sem nenhuma avaliação
        ainda (sem orçamento), concede o valor pedido — o teto efetivo
        de RAM/VRAM, o limite de FPS e a suspensão em estado CRÍTICO
        são aplicados pelo lado Rust.
        """
        if additional_budget_mb is None:
            return round(max(0.0, requested_mb), 2)
        ceiling = additional_budget_mb - (total_allocated_mb - current_granted_mb)
        return round(min(max(0.0, requested_mb), max(0.0, ceiling)), 2)

    async def _update_consumer_state(
        self,
        module_id: str,
        tracker: _ConsumerGrantTracker,
        state: str,
        ram_mb: float = 0.0,
        vram_mb: float = 0.0,
        session_id: str | None = None,
        vram_estimated: bool = False,
        session_generation: int | None = None,
    ) -> ConsumerModuleEntry:
        """Núcleo compartilhado da negociação de estado de um consumidor
        (Fase 09.2, §8): ``visual_capture`` e ``floating_overlay`` seguem
        as mesmas regras — só mudam o identificador e o rastreador.

        Estados aceitos: ``INACTIVE``, ``INITIALIZING``, ``ACTIVE``,
        ``SUSPENDED`` e ``ENDED`` (``ENDED`` volta o registro para
        ``INACTIVE`` com 0 MB). Qualquer outro estado levanta
        ``ValueError``; valores negativos de RAM/VRAM também.

        - ``ACTIVE``: operacional, concede a RAM/VRAM informada, limitada
          ao orçamento interno restante do último ``evaluate_once``.
        - ``SUSPENDED``: mantém o registro visível com operational=False,
          mas RETÉM a RAM/VRAM concedida (buffers e sessão seguem alocados
          enquanto a sessão está pausada; a retomada não realoca).
        - ``INITIALIZING``: operational=False (a sessão ainda não está
          ativa), mas CONCEDE a RAM/VRAM negociada, limitada ao
          orçamento restante — a concessão negociada vale como condição de
          admissão desde INITIALIZING até ACTIVE (Fase 08.4, item 7). Um
          ``INITIALIZING`` com concessão zero NÃO é "sem concessão": é o
          orçamento esgotado (limite real de 0 MB).
        - ``INACTIVE``/``ENDED``: operational=False e 0 MB concedidos.

        Ordenação por revisão (Fase 08.4, item 7.2): cada mudança da
        concessão (valores ou sessão) incrementa ``budget_revision``,
        devolvido na entrada do consumidor para o frontend repassar ao
        Rust (junto com ``session_id``/``session_generation``); re-informes
        idênticos mantêm a revisão. O protocolo Python–Rust permanece
        0.8.1 — nenhum envelope mudou.

        Descarte de transição atrasada (Fase 08.3, item 10): uma
        transição de sessão anterior nunca modifica o estado de uma
        sessão mais recente. É descartada (devolve a entrada corrente
        sem alterá-la) quando (a) a geração informada é menor que a
        última geração aceita, ou (b) é um encerramento (``ENDED`` /
        ``INACTIVE``) de outra sessão enquanto há uma sessão registrada.
        Sem ``session_generation`` nem ``session_id`` não há como ordenar
        — a transição é aceita (compatibilidade com clientes antigos).

        Redimensionamento: uma nova transição ``ACTIVE`` para a mesma
        sessão revalida o custo pedido contra o orçamento restante (o
        teto soma a concessão corrente de volta); pedir menos libera a
        diferença, pedir mais é limitado ao teto.
        """
        try:
            parsed_state = VisualCaptureState(state)
        except ValueError:
            raise ValueError(
                f"estado de consumidor inválido: {state!r} "
                f"(esperado um de: {', '.join(s.value for s in VisualCaptureState)})"
            ) from None
        if ram_mb < 0 or vram_mb < 0:
            raise ValueError("ram_mb e vram_mb devem ser maiores ou iguais a zero.")
        if session_generation is not None and session_generation < 0:
            raise ValueError("session_generation deve ser maior ou igual a zero.")

        async with self._lock:
            current = next(
                c for c in self._registry.list_consumers() if c.module_id == module_id
            )
            # Transição atrasada de sessão anterior: descarta sem tocar
            # no registro da sessão mais recente.
            if (
                session_generation is not None
                and tracker.session_generation is not None
                and session_generation < tracker.session_generation
            ):
                return current.model_copy()
            if (
                parsed_state in (VisualCaptureState.ENDED, VisualCaptureState.INACTIVE)
                and session_id is not None
                and tracker.session_id is not None
                and session_id != tracker.session_id
            ):
                return current.model_copy()
            if parsed_state is VisualCaptureState.ACTIVE:
                last_budget = self._last_budget
                granted_ram = self._cap_consumer_grant(
                    ram_mb,
                    current.granted_ram_mb,
                    self._registry.total_allocated_ram_mb(),
                    last_budget.ram.nexa_additional_budget_mb if last_budget else None,
                )
                granted_vram = self._cap_consumer_grant(
                    vram_mb,
                    current.granted_vram_mb,
                    self._registry.total_allocated_vram_mb(),
                    last_budget.vram.nexa_additional_budget_mb if last_budget else None,
                )
                revision = self._bump_grant_revision(
                    module_id, tracker, granted_ram, granted_vram, session_id, session_generation
                )
                tracker.session_id = session_id
                if session_generation is not None:
                    tracker.session_generation = session_generation
                tracker.vram_estimated = vram_estimated
                return self._registry.update_consumer(
                    module_id,
                    implemented=True,
                    operational=True,
                    state="ACTIVE",
                    requested_ram_mb=round(max(0.0, ram_mb), 2),
                    granted_ram_mb=granted_ram,
                    requested_vram_mb=round(max(0.0, vram_mb), 2),
                    granted_vram_mb=granted_vram,
                    vram_estimated=vram_estimated,
                    session_generation=session_generation,
                    budget_revision=revision,
                )
            if parsed_state is VisualCaptureState.SUSPENDED:
                # RAM/VRAM retidas: a sessão pausada segue alocada.
                revision = self._bump_grant_revision(
                    module_id,
                    tracker,
                    current.granted_ram_mb,
                    current.granted_vram_mb,
                    session_id,
                    session_generation,
                )
                tracker.session_id = session_id
                if session_generation is not None:
                    tracker.session_generation = session_generation
                tracker.vram_estimated = vram_estimated
                return self._registry.update_consumer(
                    module_id,
                    implemented=True,
                    operational=False,
                    state="SUSPENDED",
                    requested_ram_mb=current.requested_ram_mb,
                    granted_ram_mb=current.granted_ram_mb,
                    requested_vram_mb=current.requested_vram_mb,
                    granted_vram_mb=current.granted_vram_mb,
                    vram_estimated=vram_estimated,
                    session_generation=session_generation,
                    budget_revision=revision,
                )
            if parsed_state is VisualCaptureState.INITIALIZING:
                # A concessão negociada é a condição de admissão —
                # INITIALIZING CONCEDE (limitado ao orçamento restante),
                # com operational=False; só vira ACTIVE quando a sessão
                # começa. O pedido é registrado e a concessão é reservada
                # desde já.
                last_budget = self._last_budget
                granted_ram = self._cap_consumer_grant(
                    ram_mb,
                    current.granted_ram_mb,
                    self._registry.total_allocated_ram_mb(),
                    last_budget.ram.nexa_additional_budget_mb if last_budget else None,
                )
                granted_vram = self._cap_consumer_grant(
                    vram_mb,
                    current.granted_vram_mb,
                    self._registry.total_allocated_vram_mb(),
                    last_budget.vram.nexa_additional_budget_mb if last_budget else None,
                )
                revision = self._bump_grant_revision(
                    module_id, tracker, granted_ram, granted_vram, session_id, session_generation
                )
                tracker.session_id = session_id
                if session_generation is not None:
                    tracker.session_generation = session_generation
                tracker.vram_estimated = vram_estimated
                return self._registry.update_consumer(
                    module_id,
                    implemented=True,
                    operational=False,
                    state="INITIALIZING",
                    requested_ram_mb=round(max(0.0, ram_mb), 2),
                    granted_ram_mb=granted_ram,
                    requested_vram_mb=round(max(0.0, vram_mb), 2),
                    granted_vram_mb=granted_vram,
                    vram_estimated=vram_estimated,
                    session_generation=session_generation,
                    budget_revision=revision,
                )
            # INACTIVE e ENDED: sem sessão ativa, sem concessão.
            revision = self._bump_grant_revision(module_id, tracker, 0.0, 0.0, None, None)
            tracker.session_id = None
            tracker.session_generation = None
            tracker.vram_estimated = False
            return self._registry.update_consumer(
                module_id,
                implemented=True,
                operational=False,
                state="INACTIVE",
                requested_ram_mb=0.0,
                granted_ram_mb=0.0,
                requested_vram_mb=0.0,
                granted_vram_mb=0.0,
                vram_estimated=False,
                session_generation=None,
                budget_revision=revision,
            )

    async def update_visual_capture(
        self,
        state: str,
        ram_mb: float = 0.0,
        vram_mb: float = 0.0,
        session_id: str | None = None,
        vram_estimated: bool = False,
        session_generation: int | None = None,
    ) -> ConsumerModuleEntry:
        """Atualiza o registro do consumidor ``visual_capture`` conforme o
        estado real da sessão de captura (Fase 08.1, item 11).

        Delega ao núcleo compartilhado (Fase 09.2, §8) — o comportamento
        é o documentado em ``_update_consumer_state``.
        """
        return await self._update_consumer_state(
            "visual_capture",
            self._visual_capture_tracker,
            state,
            ram_mb,
            vram_mb,
            session_id,
            vram_estimated,
            session_generation,
        )

    async def update_floating_overlay(
        self,
        state: str,
        ram_mb: float = 0.0,
        vram_mb: float = 0.0,
        session_id: str | None = None,
        vram_estimated: bool = False,
        session_generation: int | None = None,
    ) -> ConsumerModuleEntry:
        """Atualiza o registro do consumidor ``floating_overlay`` (P3)
        conforme o estado real da sessão de overlay (Fase 09.2, §8).

        Mesmas regras do ``visual_capture`` (admissão desde INITIALIZING,
        retenção em SUSPENDED, liberação em ENDED/INACTIVE, descarte de
        transições atrasadas, revisão monotônica da concessão), com um
        rastreador próprio: as concessões dos dois consumidores nunca se
        misturam — a concessão da captura NÃO financia o overlay.

        O ``session_id`` aqui é o ID da sessão de overlay (``ovl-...``);
        a ``session_generation`` é a geração dessa sessão no Overlay
        Manager.
        """
        return await self._update_consumer_state(
            "floating_overlay",
            self._floating_overlay_tracker,
            state,
            ram_mb,
            vram_mb,
            session_id,
            vram_estimated,
            session_generation,
        )

    def _build_status_unlocked(self) -> ResourceStatusResponse:
        assert self._last_analysis is not None and self._last_budget is not None
        a = self._last_analysis
        b = self._last_budget
        last_ms = self._eval_durations_ms[-1] if self._eval_durations_ms else 0.0
        return ResourceStatusResponse(
            timestamp=datetime.now(timezone.utc).isoformat(),
            operational_state=self._controller.state,
            selection_mode=self._policy.selection_mode,
            hardware_tier=self._hardware_tier,
            requested_profile=self._policy.requested_profile,
            recommended_profile=self._controller.recommended_profile,
            effective_profile=self._controller.effective_profile,
            target_fps=b.target_fps,
            processing_resolution=b.processing_resolution,
            allowed_workers=b.allowed_workers,
            optional_workloads_paused=b.optional_workloads_paused,
            restriction_reasons=list(a.restriction_reasons),
            cpu_pressure=a.cpu.pressure,
            ram_pressure=a.ram.pressure,
            vram_pressure=a.vram.pressure,
            thermal=a.thermal,
            power=a.power,
            scheduler=self._scheduler.snapshot(),
            last_evaluation_duration_ms=last_ms,
            evaluation_count=self._eval_count,
        )

    async def get_status(self) -> ResourceStatusResponse:
        if self._last_analysis is None:
            return await self.evaluate_once()
        async with self._lock:
            return self._build_status_unlocked()

    async def get_budget(self) -> ResourceBudgetResponse:
        if self._last_budget is None:
            await self.evaluate_once()
        async with self._lock:
            assert self._last_budget is not None
            return self._last_budget.model_copy(deep=True)

    async def get_profiles(self) -> ResourceProfilesResponse:
        info = self._metrics_provider.get_hardware_info()
        cores = info.cpu.logical_cores if info else 4
        return ResourceProfilesResponse(
            selection_mode=self._policy.selection_mode,
            hardware_tier=self._hardware_tier,
            requested_profile=self._policy.requested_profile,
            effective_profile=self._controller.effective_profile,
            profiles=self._profile_manager.list_profiles(policy=self._policy, logical_cores=cores),
        )

    async def get_decisions(self, limit: int = 100) -> ResourceDecisionsResponse:
        return ResourceDecisionsResponse(
            total_recorded=self._decisions.total_recorded(),
            max_history=self._decisions.max_history,
            decisions=self._decisions.list_decisions(limit=limit),
        )

    async def get_workloads(self) -> ResourceWorkloadsResponse:
        return ResourceWorkloadsResponse(
            consumers=self._registry.list_consumers(),
            scheduler=self._scheduler.snapshot(),
        )

    async def get_diagnostics(self) -> ResourceDiagnosticsResponse:
        if self._last_analysis is None:
            await self.evaluate_once()
        assert self._last_analysis is not None
        a = self._last_analysis
        avg_ms = round(sum(self._eval_durations_ms) / len(self._eval_durations_ms), 3) if self._eval_durations_ms else 0.0
        last_ms = self._eval_durations_ms[-1] if self._eval_durations_ms else 0.0
        return ResourceDiagnosticsResponse(
            timestamp=datetime.now(timezone.utc).isoformat(),
            operational_state=self._controller.state,
            engine_running=self._running,
            evaluation_interval_seconds=self._policy.hysteresis.evaluation_interval_seconds,
            last_evaluation_duration_ms=last_ms,
            avg_evaluation_duration_ms=avg_ms,
            evaluation_count=self._eval_count,
            nvml_available=a.gpu.nvml_available,
            reliable_thermal_sensors=a.thermal.reliable_sensors_count,
            telemetry_stale=a.thermal.is_stale,
            hysteresis_active_hold=(
                self._controller.persistent_pressure_seconds() > 0.0
                or self._controller.recovery_stable_seconds() > 0.0
            ),
            seconds_since_last_profile_change=self._controller.seconds_since_last_change(),
            persistent_pressure_duration_seconds=self._controller.persistent_pressure_seconds(),
            recovery_stable_duration_seconds=self._controller.recovery_stable_seconds(),
            safety_guarantees=[
                "Sem overclock ou undervolt automático",
                "Sem alteração de registro ou planos de energia do Windows",
                "Sem alteração global de afinidade ou prioridade de processos externos",
                "Sem encerramento de aplicativos do usuário",
            ],
        )

    async def get_stream_summary(self) -> ResourceStreamSummary:
        if self._last_analysis is None or self._last_budget is None:
            await self.evaluate_once()
        async with self._lock:
            assert self._last_analysis is not None and self._last_budget is not None
            a = self._last_analysis
            b = self._last_budget
            # Fase 08.3 (item 7): cada resumo servido carimba o instante —
            # o loop do WebSocket chama este método imediatamente antes de
            # publicar o pacote, então este carimbo é o "último pacote
            # publicado" da cadeia de diagnóstico.
            self._last_stream_summary_served_at = datetime.now(timezone.utc).isoformat()
            return ResourceStreamSummary(
                session_id=getattr(self._metrics_provider, "instance_id", hardware_monitor.instance_id),
                evaluation_sequence=self._eval_count,
                is_stale=False,
                operational_state=self._controller.state,
                selection_mode=self._policy.selection_mode,
                hardware_tier=self._hardware_tier,
                requested_profile=self._policy.requested_profile,
                effective_profile=self._controller.effective_profile,
                target_fps=b.target_fps,
                processing_resolution=b.processing_resolution,
                allowed_workers=b.allowed_workers,
                optional_workloads_paused=b.optional_workloads_paused,
                cpu_moving_average_percent=a.cpu.moving_average_percent,
                cpu_pressure=a.cpu.pressure,
                ram_available_mb=a.ram.os_available_mb,
                nexa_ram_budget_mb=a.ram.nexa_additional_budget_mb,
                ram_pressure=a.ram.pressure,
                vram_available=a.vram.available,
                vram_free_mb=a.vram.free_mb,
                nexa_vram_budget_mb=a.vram.nexa_additional_budget_mb,
                vram_pressure=a.vram.pressure,
                thermal_state=a.thermal.state,
                highest_temp_celsius=a.thermal.highest_celsius,
                power_mode=a.power.mode,
                last_hardware_sample_sequence=self._last_hardware_sample_sequence,
                last_hardware_sample_age_seconds=self._last_hardware_sample_age_seconds,
                last_evaluation_at=self._last_evaluation_at,
                last_stream_summary_served_at=self._last_stream_summary_served_at,
                restriction_reasons=list(a.restriction_reasons),
                recent_decisions=self._decisions.list_decisions(limit=8),
                # Fase 06.2: o resumo do stream carrega o orçamento completo e o
                # snapshot do agendador, para que o frontend não precise mesclar
                # parcialmente nem recorrer a polling HTTP paralelo.
                budget=b.model_copy(deep=True),
                scheduler=self._scheduler.snapshot(),
            )

resource_manager = ResourceManagementEngine()