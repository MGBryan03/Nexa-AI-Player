from __future__ import annotations

import asyncio
from collections import deque
from dataclasses import dataclass, field
import math
import time
from typing import Any, Awaitable, Callable, Protocol
from app.schemas.resources import (
    SchedulerLifecycleState,
    SchedulerStatsSnapshot,
    TaskPriority,
)

# Limite conservador quando o orçamento de RAM é desconhecido: sem um
# orçamento confiável, só cargas leves são admitidas. Cargas acima deste
# valor são rejeitadas até que a telemetria informe um orçamento válido.
UNKNOWN_RAM_HEAVY_THRESHOLD_MB = 256.0

PRIORITY_RANK: dict[TaskPriority, int] = {
    TaskPriority.P0: 0,
    TaskPriority.P1: 1,
    TaskPriority.P2: 2,
    TaskPriority.P3: 3,
    TaskPriority.P4: 4,
}


class ClockFn(Protocol):
    def __call__(self) -> float: ...


class BackpressureRejectedError(RuntimeError):
    """Fila saturada, orçamento insuficiente ou cargas opcionais suspensas."""


class InvalidTaskEstimateError(BackpressureRejectedError, ValueError):
    """Estimativa de recurso inválida (negativa, infinita ou NaN). Rejeição estruturada."""


def _validate_estimate(value: float, label: str) -> float:
    """Valida uma estimativa de recurso: número real, finito e não negativo."""
    try:
        number = float(value)
    except (TypeError, ValueError) as exc:
        raise InvalidTaskEstimateError(f"Estimativa de {label} inválida: valor não numérico ({value!r}).") from exc
    if not math.isfinite(number) or number < 0.0:
        raise InvalidTaskEstimateError(
            f"Estimativa de {label} inválida: {value!r} (esperado número finito >= 0)."
        )
    return number


@dataclass
class ScheduledTaskItem:
    task_id: str
    name: str
    priority: TaskPriority
    coro_factory: Callable[[], Awaitable[Any]]
    timeout_seconds: float
    enqueued_at: float
    future: asyncio.Future[Any]
    estimated_ram_mb: float = 0.0
    estimated_vram_mb: float = 0.0
    cancel_event: asyncio.Event = field(default_factory=asyncio.Event)
    cancelled: bool = field(default=False)


class WorkloadScheduler:
    """Agendador interno com ciclo de vida explícito, P0 limitado, cancelamento ativo, anti-starvation e controle de admissão."""

    def __init__(
        self,
        max_queue_size: int = 64,
        max_concurrency: int = 2,
        max_p0_concurrency: int = 1,
        aging_threshold_seconds: float = 0.25,
        clock: ClockFn | None = None,
    ) -> None:
        self._max_queue_size = max(4, min(512, max_queue_size))
        self._max_concurrency = max(1, min(16, max_concurrency))
        self._max_p0_concurrency = max(1, min(4, max_p0_concurrency))
        self._aging_threshold_seconds = max(0.01, aging_threshold_seconds)
        self._clock: ClockFn = clock or time.monotonic

        self._lifecycle_state: SchedulerLifecycleState = SchedulerLifecycleState.RUNNING
        self._queues: dict[TaskPriority, deque[ScheduledTaskItem]] = {
            prio: deque() for prio in TaskPriority
        }
        self._items_by_id: dict[str, ScheduledTaskItem] = {}
        self._running_tasks: dict[str, asyncio.Task[Any]] = {}
        self._running_items: dict[str, ScheduledTaskItem] = {}

        self._available_ram_budget_mb: float | None = None
        self._available_vram_budget_mb: float | None = None
        self._vram_available: bool = True
        self._reserved_ram_mb: float = 0.0
        self._reserved_vram_mb: float = 0.0
        self._last_admission_reason: str | None = None

        self._accepting_optional = True
        self._completed = 0
        self._cancelled = 0
        self._rejected = 0
        self._admission_denied = 0
        self._timed_out = 0
        self._high_prio_streak = 0
        self._low_prio_toggle = 0
        self._counter = 0

    @property
    def lifecycle_state(self) -> SchedulerLifecycleState:
        return self._lifecycle_state

    @property
    def reserved_ram_mb(self) -> float:
        return round(max(0.0, self._reserved_ram_mb), 2)

    @property
    def reserved_vram_mb(self) -> float:
        return round(max(0.0, self._reserved_vram_mb), 2)

    def initialize(self) -> None:
        """Reinicializa o scheduler para um novo ciclo.

        Só é permitida após o encerramento efetivo (STOPPED) ou sobre uma
        instância sem tarefas ativas. Rejeita a operação se houver tarefas
        em execução/enfileiradas ou se o ciclo anterior ainda estiver em
        transição (INITIALIZING/STOPPING), para não perder o acompanhamento
        de tarefas ativas.
        """
        if self._lifecycle_state in (SchedulerLifecycleState.INITIALIZING, SchedulerLifecycleState.STOPPING):
            raise RuntimeError(
                f"initialize() rejeitado: scheduler em transição ({self._lifecycle_state.value}); "
                "aguarde a conclusão do ciclo anterior."
            )
        if self._running_tasks or self.total_queued() > 0:
            raise RuntimeError(
                "initialize() rejeitado: existem tarefas em execução ou enfileiradas; "
                "encerre o scheduler antes de reinicializar."
            )
        self._lifecycle_state = SchedulerLifecycleState.INITIALIZING
        for prio in TaskPriority:
            self._queues[prio].clear()
        self._items_by_id.clear()
        self._running_tasks.clear()
        self._running_items.clear()
        self._reserved_ram_mb = 0.0
        self._reserved_vram_mb = 0.0
        self._high_prio_streak = 0
        self._low_prio_toggle = 0
        self._accepting_optional = True
        self._last_admission_reason = None
        self._lifecycle_state = SchedulerLifecycleState.RUNNING

    def update_budget_limits(
        self,
        available_ram_budget_mb: float | None,
        available_vram_budget_mb: float | None,
        vram_available: bool = True,
    ) -> None:
        if available_ram_budget_mb is not None:
            available_ram_budget_mb = _validate_estimate(available_ram_budget_mb, "orçamento RAM")
        if available_vram_budget_mb is not None:
            available_vram_budget_mb = _validate_estimate(available_vram_budget_mb, "orçamento VRAM")
        self._available_ram_budget_mb = available_ram_budget_mb
        self._available_vram_budget_mb = available_vram_budget_mb
        self._vram_available = vram_available
        self._reevaluate_queued_after_budget_change()

    def _reevaluate_queued_after_budget_change(self) -> None:
        """Reavalia tarefas enfileiradas apos mudanca de orcamento.

        Contabiliza apenas as tarefas em execucao e as tarefas de maior
        prioridade ja preservadas nesta passada, evitando que reservas de
        baixa prioridade ainda nao reavaliadas provoquem a rejeicao de
        tarefas prioritarias.
        """
        committed_ram = sum(item.estimated_ram_mb for item in self._running_items.values())
        committed_vram = sum(item.estimated_vram_mb for item in self._running_items.values())

        for prio in (TaskPriority.P0, TaskPriority.P1, TaskPriority.P2, TaskPriority.P3, TaskPriority.P4):
            queue = self._queues[prio]
            kept: deque[ScheduledTaskItem] = deque()
            while queue:
                item = queue.popleft()
                if item.cancelled or item.future.done():
                    self._items_by_id.pop(item.task_id, None)
                    continue
                if item.priority == TaskPriority.P0 and item.estimated_ram_mb == 0.0 and item.estimated_vram_mb == 0.0:
                    kept.append(item)
                    continue

                fits = True
                reason = ''
                if item.estimated_ram_mb > 0.0:
                    if self._available_ram_budget_mb is None:
                        if item.estimated_ram_mb > UNKNOWN_RAM_HEAVY_THRESHOLD_MB:
                            fits = False
                            reason = 'Orcamento de RAM desconhecido para carga pesada.'
                    elif committed_ram + item.estimated_ram_mb > self._available_ram_budget_mb + 1e-6:
                        fits = False
                        reason = 'Orcamento de RAM insuficiente apos reducao.'

                if fits and item.estimated_vram_mb > 0.0:
                    if not self._vram_available or self._available_vram_budget_mb is None:
                        fits = False
                        reason = 'VRAM indisponivel ou desconhecida apos reducao.'
                    elif committed_vram + item.estimated_vram_mb > self._available_vram_budget_mb + 1e-6:
                        fits = False
                        reason = 'Orcamento de VRAM insuficiente apos reducao.'

                if fits:
                    committed_ram += item.estimated_ram_mb
                    committed_vram += item.estimated_vram_mb
                    kept.append(item)
                    continue

                self._items_by_id.pop(item.task_id, None)
                self._rejected += 1
                self._admission_denied += 1
                self._last_admission_reason = reason
                if not item.future.done():
                    item.future.cancel()
            self._queues[prio] = kept

        self._reserved_ram_mb = round(max(0.0, committed_ram), 4)
        self._reserved_vram_mb = round(max(0.0, committed_vram), 4)

    def _fits_current_budget(self, item: ScheduledTaskItem) -> tuple[bool, str]:
        """Verifica se a reserva de um item ainda cabe no orçamento atual."""
        req_ram = item.estimated_ram_mb
        req_vram = item.estimated_vram_mb
        if req_ram > 0.0:
            if self._available_ram_budget_mb is None:
                if req_ram > UNKNOWN_RAM_HEAVY_THRESHOLD_MB:
                    return False, (
                        "Política conservadora de RAM: orçamento RAM desconhecido após "
                        f"redução; carga de {req_ram:.1f} MB rejeitada."
                    )
            else:
                free_ram = self._available_ram_budget_mb - (self._reserved_ram_mb - req_ram)
                if req_ram > free_ram:
                    return False, (
                        "Orçamento RAM insuficiente após redução: solicitado "
                        f"{req_ram:.1f} MB, disponível lógico {max(0.0, free_ram):.1f} MB."
                    )
        if req_vram > 0.0:
            if not self._vram_available or self._available_vram_budget_mb is None:
                return False, "Política conservadora de VRAM: telemetria VRAM indisponível/desconhecida para carga GPU."
            free_vram = self._available_vram_budget_mb - (self._reserved_vram_mb - req_vram)
            if req_vram > free_vram:
                return False, (
                    "Orçamento VRAM insuficiente após redução: solicitado "
                    f"{req_vram:.1f} MB, disponível lógico {max(0.0, free_vram):.1f} MB."
                )
        return True, "Reserva mantida após reavaliação de orçamento"

    def set_max_queue_size(self, size: int) -> None:
        self._max_queue_size = max(4, min(512, size))

    def set_max_concurrency(self, concurrency: int) -> None:
        self._max_concurrency = max(1, min(16, concurrency))
        self._pump()

    def set_max_p0_concurrency(self, concurrency: int) -> None:
        self._max_p0_concurrency = max(1, min(4, concurrency))
        self._pump()

    def set_accepting_optional(self, accepting: bool) -> None:
        self._accepting_optional = accepting
        if self._lifecycle_state not in (
            SchedulerLifecycleState.INITIALIZING,
            SchedulerLifecycleState.STOPPING,
            SchedulerLifecycleState.STOPPED,
        ):
            self._lifecycle_state = (
                SchedulerLifecycleState.RUNNING if accepting else SchedulerLifecycleState.PAUSED
            )
        if not accepting:
            for prio in (TaskPriority.P3, TaskPriority.P4):
                while self._queues[prio]:
                    item = self._queues[prio].popleft()
                    if item.cancelled:
                        self._items_by_id.pop(item.task_id, None)
                        continue
                    item.cancelled = True
                    item.cancel_event.set()
                    self._items_by_id.pop(item.task_id, None)
                    self._release_reservation(item)
                    self._cancelled += 1
                    if not item.future.done():
                        item.future.cancel()

            for task_id, item in list(self._running_items.items()):
                if item.priority in (TaskPriority.P3, TaskPriority.P4) and not item.cancelled:
                    item.cancelled = True
                    item.cancel_event.set()
                    running = self._running_tasks.get(task_id)
                    if running is not None and not running.done():
                        running.cancel()
                    self._cancelled += 1

    def total_queued(self) -> int:
        return sum(len(q) for q in self._queues.values())

    def _active_p0_count(self) -> int:
        return sum(1 for item in self._running_items.values() if item.priority == TaskPriority.P0)

    def _active_normal_count(self) -> int:
        return sum(1 for item in self._running_items.values() if item.priority != TaskPriority.P0)
    def _check_and_reserve_admission(
        self,
        priority: TaskPriority,
        estimated_ram_mb: float,
        estimated_vram_mb: float,
    ) -> tuple[bool, str]:
        req_ram = float(estimated_ram_mb)
        req_vram = float(estimated_vram_mb)
        if not (math.isfinite(req_ram) and req_ram >= 0.0 and math.isfinite(req_vram) and req_vram >= 0.0):
            return False, "Estimativa de recurso inválida: valores devem ser finitos e não negativos."

        if priority == TaskPriority.P0 and req_ram == 0.0 and req_vram == 0.0:
            return True, "Admissão P0 crítica autorizada"

        if req_ram > 0.0:
            if self._available_ram_budget_mb is None:
                if req_ram > UNKNOWN_RAM_HEAVY_THRESHOLD_MB:
                    return (
                        False,
                        "Política conservadora de RAM: orçamento RAM desconhecido; "
                        f"carga pesada de {req_ram:.1f} MB rejeitada (limite sem orçamento confiável: "
                        f"{UNKNOWN_RAM_HEAVY_THRESHOLD_MB:.0f} MB).",
                    )
            elif req_ram > self._available_ram_budget_mb - self._reserved_ram_mb:
                free_logical_ram = self._available_ram_budget_mb - self._reserved_ram_mb
                return (
                    False,
                    f"Orçamento RAM insuficiente: solicitado {req_ram:.1f} MB, disponível lógico {max(0.0, free_logical_ram):.1f} MB.",
                )

        if req_vram > 0.0:
            if not self._vram_available or self._available_vram_budget_mb is None:
                return (
                    False,
                    "Política conservadora de VRAM: telemetria VRAM indisponível/desconhecida para carga GPU.",
                )
            free_logical_vram = self._available_vram_budget_mb - self._reserved_vram_mb
            if req_vram > free_logical_vram:
                return (
                    False,
                    f"Orçamento VRAM insuficiente: solicitado {req_vram:.1f} MB, disponível lógico {max(0.0, free_logical_vram):.1f} MB.",
                )

        self._reserved_ram_mb += req_ram
        self._reserved_vram_mb += req_vram
        return True, "Orçamento lógico reservado com sucesso"

    def _release_reservation(self, item: ScheduledTaskItem) -> None:
        if item.estimated_ram_mb > 0.0:
            self._reserved_ram_mb = max(0.0, self._reserved_ram_mb - item.estimated_ram_mb)
        if item.estimated_vram_mb > 0.0:
            self._reserved_vram_mb = max(0.0, self._reserved_vram_mb - item.estimated_vram_mb)

    def submit(
        self,
        name: str,
        coro_factory: Callable[[], Awaitable[Any]],
        priority: TaskPriority = TaskPriority.P2,
        timeout_seconds: float = 5.0,
        estimated_ram_mb: float = 0.0,
        estimated_vram_mb: float = 0.0,
    ) -> tuple[str, asyncio.Future[Any]]:
        if self._lifecycle_state == SchedulerLifecycleState.STOPPED:
            self._rejected += 1
            raise BackpressureRejectedError("Agendador encerrado (STOPPED); reinicialize antes de submeter tarefas.")

        if self._lifecycle_state == SchedulerLifecycleState.INITIALIZING:
            self._rejected += 1
            raise BackpressureRejectedError("Agendador em inicialização (INITIALIZING); aguarde a conclusão do ciclo.")

        if self._lifecycle_state == SchedulerLifecycleState.STOPPING and priority != TaskPriority.P0:
            self._rejected += 1
            raise BackpressureRejectedError("Agendador em encerramento (STOPPING); apenas tarefas P0 são aceitas.")

        try:
            estimated_ram_mb = _validate_estimate(estimated_ram_mb, "RAM")
            estimated_vram_mb = _validate_estimate(estimated_vram_mb, "VRAM")
        except InvalidTaskEstimateError:
            self._rejected += 1
            raise

        if not self._accepting_optional and priority in (TaskPriority.P3, TaskPriority.P4):
            self._rejected += 1
            raise BackpressureRejectedError("Cargas opcionais (P3/P4) suspensas pela política operacional.")

        if priority == TaskPriority.P0:
            p0_limit = max(2, self._max_p0_concurrency * 2)
            if len(self._queues[TaskPriority.P0]) >= p0_limit:
                self._rejected += 1
                raise BackpressureRejectedError(f"Fila crítica P0 saturada ({p0_limit} entradas).")
        elif self.total_queued() >= self._max_queue_size:
            self._rejected += 1
            raise BackpressureRejectedError(
                f"Contrapressão ativa: fila atingiu o limite máximo ({self._max_queue_size} entradas)."
            )

        admitted, reason = self._check_and_reserve_admission(
            priority=priority,
            estimated_ram_mb=estimated_ram_mb,
            estimated_vram_mb=estimated_vram_mb,
        )
        self._last_admission_reason = reason
        if not admitted:
            self._rejected += 1
            self._admission_denied += 1
            raise BackpressureRejectedError(reason)

        self._counter += 1
        task_id = f"task-{self._counter:05d}"
        loop = asyncio.get_running_loop()
        fut: asyncio.Future[Any] = loop.create_future()
        item = ScheduledTaskItem(
            task_id=task_id,
            name=name,
            priority=priority,
            coro_factory=coro_factory,
            timeout_seconds=max(0.05, timeout_seconds),
            enqueued_at=self._clock(),
            future=fut,
            estimated_ram_mb=estimated_ram_mb,
            estimated_vram_mb=estimated_vram_mb,
        )
        self._queues[priority].append(item)
        self._items_by_id[task_id] = item
        self._pump()
        return task_id, fut
    def cancel(self, task_id: str) -> bool:
        item = self._items_by_id.pop(task_id, None)
        if item is not None:
            if item.cancelled:
                return False
            item.cancelled = True
            item.cancel_event.set()
            with_q = self._queues[item.priority]
            if item in with_q:
                with_q.remove(item)
            self._release_reservation(item)
            self._cancelled += 1
            if not item.future.done():
                item.future.cancel()
            return True

        running = self._running_tasks.get(task_id)
        if running is not None and not running.done():
            running_item = self._running_items.get(task_id)
            if running_item is not None:
                if running_item.cancelled:
                    return False
                running_item.cancelled = True
                running_item.cancel_event.set()
            running.cancel()
            self._cancelled += 1
            return True
        return False

    def _pop_low_priority_fair(self, now: float) -> ScheduledTaskItem | None:
        q3 = self._queues[TaskPriority.P3]
        q4 = self._queues[TaskPriority.P4]
        if not q3 and not q4:
            return None
        if not q3:
            return q4.popleft()
        if not q4:
            return q3.popleft()

        p4_wait = now - q4[0].enqueued_at
        if p4_wait >= self._aging_threshold_seconds:
            self._low_prio_toggle = 0
            return q4.popleft()

        if self._low_prio_toggle >= 2:
            self._low_prio_toggle = 0
            return q4.popleft()
        self._low_prio_toggle += 1
        return q3.popleft()

    def _pop_next_normal_item(self) -> ScheduledTaskItem | None:
        now = self._clock()
        if self._high_prio_streak >= 4:
            low_item = self._pop_low_priority_fair(now)
            if low_item is not None:
                self._high_prio_streak = 0
                return low_item

        for prio in (TaskPriority.P1, TaskPriority.P2):
            if self._queues[prio]:
                self._high_prio_streak += 1
                return self._queues[prio].popleft()

        low_item = self._pop_low_priority_fair(now)
        if low_item is not None:
            self._high_prio_streak = 0
            return low_item
        return None

    def _pump(self) -> None:
        while self._queues[TaskPriority.P0] and self._active_p0_count() < self._max_p0_concurrency:
            item = self._queues[TaskPriority.P0].popleft()
            self._items_by_id.pop(item.task_id, None)
            if item.cancelled or item.future.done():
                self._release_reservation(item)
                continue
            self._running_items[item.task_id] = item
            runner = asyncio.create_task(self._execute_item(item))
            self._running_tasks[item.task_id] = runner
            runner.add_done_callback(
                lambda _t, task_id=item.task_id, it=item: self._on_runner_done(task_id, it)
            )

        normal_queued = sum(
            len(self._queues[p]) for p in (TaskPriority.P1, TaskPriority.P2, TaskPriority.P3, TaskPriority.P4)
        )
        while self._active_normal_count() < self._max_concurrency and normal_queued > 0:
            item = self._pop_next_normal_item()
            if item is None:
                break
            normal_queued -= 1
            self._items_by_id.pop(item.task_id, None)
            if item.cancelled or item.future.done():
                self._release_reservation(item)
                continue
            self._running_items[item.task_id] = item
            runner = asyncio.create_task(self._execute_item(item))
            self._running_tasks[item.task_id] = runner
            runner.add_done_callback(
                lambda _t, task_id=item.task_id, it=item: self._on_runner_done(task_id, it)
            )

    def _on_runner_done(self, task_id: str, item: ScheduledTaskItem) -> None:
        """Limpeza de segurança quando o runner asyncio termina.

        Normalmente o `finally` de `_execute_item` já removeu o item e
        liberou a reserva. Este callback cobre o caso em que a tarefa foi
        cancelada antes do primeiro passo (o corpo da corrotina nunca
        executa e o `finally` não roda): sem ele, a reserva vazaria, o
        futuro ficaria pendente para sempre e a contagem de tarefas em
        execução ficaria incorreta, travando o `_pump`.
        """
        was_running = self._running_items.pop(task_id, None) is not None
        self._running_tasks.pop(task_id, None)
        if was_running:
            self._release_reservation(item)
            if not item.future.done():
                item.future.cancel()
        self._pump()

    async def _execute_item(self, item: ScheduledTaskItem) -> None:
        try:
            result = await asyncio.wait_for(item.coro_factory(), timeout=item.timeout_seconds)
            self._completed += 1
            if not item.future.done():
                item.future.set_result(result)
        except asyncio.TimeoutError:
            self._timed_out += 1
            if not item.future.done():
                item.future.set_exception(
                    TimeoutError(f"Tarefa {item.task_id} excedeu timeout de {item.timeout_seconds}s")
                )
        except asyncio.CancelledError:
            if not item.future.done():
                item.future.cancel()
        except Exception as exc:
            if not item.future.done():
                item.future.set_exception(exc)
        finally:
            self._release_reservation(item)
            self._running_items.pop(item.task_id, None)
            self._running_tasks.pop(item.task_id, None)
            self._pump()

    async def shutdown(self) -> None:
        if self._lifecycle_state == SchedulerLifecycleState.STOPPED:
            return
        self._lifecycle_state = SchedulerLifecycleState.STOPPING
        for prio in TaskPriority:
            while self._queues[prio]:
                item = self._queues[prio].popleft()
                item.cancelled = True
                item.cancel_event.set()
                self._items_by_id.pop(item.task_id, None)
                self._release_reservation(item)
                self._cancelled += 1
                if not item.future.done():
                    item.future.cancel()

        running = list(self._running_tasks.values())
        for task in running:
            if not task.done():
                task.cancel()
        if running:
            await asyncio.gather(*running, return_exceptions=True)
        # Garante liquidação determinística: futuros de itens que estavam em
        # execução não podem ficar pendentes se o runner foi cancelado antes
        # do primeiro passo (callback de conclusão pode ainda não ter rodado).
        for item in list(self._running_items.values()):
            if not item.future.done():
                item.future.cancel()
        self._running_tasks.clear()
        self._running_items.clear()
        self._reserved_ram_mb = 0.0
        self._reserved_vram_mb = 0.0
        self._lifecycle_state = SchedulerLifecycleState.STOPPED

    def snapshot(self) -> SchedulerStatsSnapshot:
        return SchedulerStatsSnapshot(
            lifecycle_state=self._lifecycle_state,
            max_queue_size=self._max_queue_size,
            max_concurrency=self._max_concurrency,
            max_p0_concurrency=self._max_p0_concurrency,
            queued_tasks=self.total_queued(),
            running_tasks=len(self._running_tasks),
            active_p0_tasks=self._active_p0_count(),
            completed_tasks=self._completed,
            cancelled_tasks=self._cancelled,
            rejected_backpressure_tasks=self._rejected,
            admission_denied_tasks=self._admission_denied,
            timed_out_tasks=self._timed_out,
            reserved_ram_mb=self.reserved_ram_mb,
            reserved_vram_mb=self.reserved_vram_mb,
            last_admission_reason=self._last_admission_reason,
            queue_by_priority={prio.value: len(self._queues[prio]) for prio in TaskPriority},
            accepting_optional_workloads=self._accepting_optional,
        )