from __future__ import annotations

import asyncio
from collections import deque
from dataclasses import dataclass, field
import time
from typing import Any, Awaitable, Callable, Protocol
from app.schemas.resources import SchedulerStatsSnapshot, TaskPriority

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
    """Fila do agendador saturada ou cargas opcionais suspensas."""


@dataclass
class ScheduledTaskItem:
    task_id: str
    name: str
    priority: TaskPriority
    coro_factory: Callable[[], Awaitable[Any]]
    timeout_seconds: float
    enqueued_at: float
    future: asyncio.Future[Any]
    cancelled: bool = field(default=False)


class WorkloadScheduler:
    """Agendador interno com filas limitadas, cancelamento, prioridades P0..P4, timeout, concorrência, anti-starvation e contrapressão."""

    def __init__(
        self,
        max_queue_size: int = 64,
        max_concurrency: int = 2,
        clock: ClockFn | None = None,
    ) -> None:
        self._max_queue_size = max(4, min(512, max_queue_size))
        self._max_concurrency = max(1, min(16, max_concurrency))
        self._clock: ClockFn = clock or time.monotonic
        self._queues: dict[TaskPriority, deque[ScheduledTaskItem]] = {
            prio: deque() for prio in TaskPriority
        }
        self._items_by_id: dict[str, ScheduledTaskItem] = {}
        self._running_tasks: dict[str, asyncio.Task[Any]] = {}
        self._accepting_optional = True
        self._shutting_down = False
        self._completed = 0
        self._cancelled = 0
        self._rejected = 0
        self._timed_out = 0
        self._high_prio_streak = 0
        self._counter = 0

    def set_max_queue_size(self, size: int) -> None:
        self._max_queue_size = max(4, min(512, size))

    def set_max_concurrency(self, concurrency: int) -> None:
        self._max_concurrency = max(1, min(16, concurrency))
        self._pump()

    def set_accepting_optional(self, accepting: bool) -> None:
        self._accepting_optional = accepting
        if not accepting:
            for prio in (TaskPriority.P3, TaskPriority.P4):
                while self._queues[prio]:
                    item = self._queues[prio].popleft()
                    item.cancelled = True
                    self._items_by_id.pop(item.task_id, None)
                    self._cancelled += 1
                    if not item.future.done():
                        item.future.cancel()

    def total_queued(self) -> int:
        return sum(len(q) for q in self._queues.values())

    def submit(
        self,
        name: str,
        coro_factory: Callable[[], Awaitable[Any]],
        priority: TaskPriority = TaskPriority.P2,
        timeout_seconds: float = 5.0,
    ) -> tuple[str, asyncio.Future[Any]]:
        if self._shutting_down and priority != TaskPriority.P0:
            self._rejected += 1
            raise BackpressureRejectedError("Agendador em encerramento; apenas tarefas P0 são aceitas.")

        if not self._accepting_optional and priority in (TaskPriority.P3, TaskPriority.P4):
            self._rejected += 1
            raise BackpressureRejectedError("Cargas opcionais (P3/P4) suspensas pela política operacional.")

        if priority != TaskPriority.P0 and self.total_queued() >= self._max_queue_size:
            self._rejected += 1
            raise BackpressureRejectedError(
                f"Contrapressão ativa: fila atingiu o limite máximo ({self._max_queue_size} entradas)."
            )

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
        )
        self._queues[priority].append(item)
        self._items_by_id[task_id] = item
        self._pump()
        return task_id, fut

    def cancel(self, task_id: str) -> bool:
        item = self._items_by_id.pop(task_id, None)
        if item is not None:
            item.cancelled = True
            with_q = self._queues[item.priority]
            if item in with_q:
                with_q.remove(item)
            self._cancelled += 1
            if not item.future.done():
                item.future.cancel()
            return True

        running = self._running_tasks.get(task_id)
        if running is not None and not running.done():
            running.cancel()
            self._cancelled += 1
            return True
        return False

    def _pop_next_item(self) -> ScheduledTaskItem | None:
        if self._queues[TaskPriority.P0]:
            return self._queues[TaskPriority.P0].popleft()

        # Prevenção de starvation: a cada 4 tarefas de alta prioridade, cede 1 vaga se houver P3/P4 aguardando
        if self._high_prio_streak >= 4:
            for low_prio in (TaskPriority.P3, TaskPriority.P4):
                if self._queues[low_prio]:
                    self._high_prio_streak = 0
                    return self._queues[low_prio].popleft()

        for prio in (TaskPriority.P1, TaskPriority.P2, TaskPriority.P3, TaskPriority.P4):
            if self._queues[prio]:
                if prio in (TaskPriority.P1, TaskPriority.P2):
                    self._high_prio_streak += 1
                else:
                    self._high_prio_streak = 0
                return self._queues[prio].popleft()
        return None

    def _pump(self) -> None:
        while self._queues[TaskPriority.P0] or (
            len(self._running_tasks) < self._max_concurrency and self.total_queued() > 0
        ):
            item = self._pop_next_item()
            if item is None:
                break
            self._items_by_id.pop(item.task_id, None)
            if item.cancelled or item.future.done():
                continue
            runner = asyncio.create_task(self._execute_item(item))
            self._running_tasks[item.task_id] = runner

    async def _execute_item(self, item: ScheduledTaskItem) -> None:
        try:
            result = await asyncio.wait_for(item.coro_factory(), timeout=item.timeout_seconds)
            self._completed += 1
            if not item.future.done():
                item.future.set_result(result)
        except asyncio.TimeoutError:
            self._timed_out += 1
            if not item.future.done():
                item.future.set_exception(TimeoutError(f"Tarefa {item.task_id} excedeu timeout de {item.timeout_seconds}s"))
        except asyncio.CancelledError:
            if not item.future.done():
                item.future.cancel()
        except Exception as exc:
            if not item.future.done():
                item.future.set_exception(exc)
        finally:
            self._running_tasks.pop(item.task_id, None)
            self._pump()

    async def shutdown(self) -> None:
        """Encerra todas as tarefas pendentes e em execução sem deixar tarefas abandonadas."""
        self._shutting_down = True
        for prio in TaskPriority:
            while self._queues[prio]:
                item = self._queues[prio].popleft()
                item.cancelled = True
                self._items_by_id.pop(item.task_id, None)
                self._cancelled += 1
                if not item.future.done():
                    item.future.cancel()

        running = list(self._running_tasks.values())
        for task in running:
            if not task.done():
                task.cancel()
        if running:
            await asyncio.gather(*running, return_exceptions=True)
        self._running_tasks.clear()

    def snapshot(self) -> SchedulerStatsSnapshot:
        return SchedulerStatsSnapshot(
            max_queue_size=self._max_queue_size,
            queued_tasks=self.total_queued(),
            running_tasks=len(self._running_tasks),
            completed_tasks=self._completed,
            cancelled_tasks=self._cancelled,
            rejected_backpressure_tasks=self._rejected,
            timed_out_tasks=self._timed_out,
            queue_by_priority={prio.value: len(self._queues[prio]) for prio in TaskPriority},
            accepting_optional_workloads=self._accepting_optional,
        )