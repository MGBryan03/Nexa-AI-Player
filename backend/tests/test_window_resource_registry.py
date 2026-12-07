"""Testes do registro do Window Manager como consumidor de recursos.

Fase 07.1 (itens 10 e 15): o Window Manager (Rust, desktop) passa a ser
um consumidor efetivo no Resource Registry — prioridade P1, estado
operacional e orçamento de 10 MB de RAM — durante todo o ciclo de vida
do app, e não só enquanto a página Windows está aberta.
"""

from __future__ import annotations

import pytest

from app.schemas.resources import TaskPriority
from app.services.resources.resource_manager import ResourceManagementEngine
from app.services.resources.resource_registry import ResourceRegistry


@pytest.fixture
def anyio_backend():
    return "asyncio"


class _FailingMetrics:
    """Provedor de métricas que sempre falha: o engine deve degradar para
    o tier Balanced sem quebrar o `start()`."""

    def get_hardware_info(self):
        raise RuntimeError("sem hardware real neste teste")

    async def get_hardware_metrics(self):
        raise RuntimeError("sem hardware real neste teste")


def _window_manager(registry: ResourceRegistry):
    return next(c for c in registry.list_consumers() if c.module_id == "window_manager")


def test_registry_update_consumer_marks_window_manager_active():
    registry = ResourceRegistry()
    before = _window_manager(registry)
    assert before.implemented is False
    assert before.operational is False
    assert before.state == "PLANNED_NOT_IMPLEMENTED"

    updated = registry.update_consumer(
        "window_manager",
        implemented=True,
        operational=True,
        state="ACTIVE",
        requested_ram_mb=10.0,
        granted_ram_mb=10.0,
    )
    assert updated.implemented is True
    assert updated.operational is True
    assert updated.state == "ACTIVE"
    assert updated.priority == TaskPriority.P1
    assert updated.requested_ram_mb == 10.0
    assert updated.granted_ram_mb == 10.0

    listed = _window_manager(registry)
    assert listed.state == "ACTIVE"
    assert registry.total_allocated_ram_mb() == 10.0


def test_registry_update_consumer_rejects_unknown_module():
    registry = ResourceRegistry()
    with pytest.raises(KeyError):
        registry.update_consumer("modulo_inexistente", operational=True)


def test_registry_reset_restores_planned_state():
    registry = ResourceRegistry()
    registry.update_consumer(
        "window_manager", implemented=True, operational=True, state="ACTIVE"
    )
    registry.reset()
    window_manager = _window_manager(registry)
    assert window_manager.implemented is False
    assert window_manager.operational is False
    assert window_manager.state == "PLANNED_NOT_IMPLEMENTED"
    assert registry.total_allocated_ram_mb() == 0.0


@pytest.mark.anyio
async def test_engine_start_registers_window_manager_consumer():
    engine = ResourceManagementEngine(metrics_provider=_FailingMetrics())
    await engine.start()
    try:
        consumers = {c.module_id: c for c in engine.registry.list_consumers()}
        assert len(consumers) == 8
        window_manager = consumers["window_manager"]
        assert window_manager.implemented is True
        assert window_manager.operational is True
        assert window_manager.state == "ACTIVE"
        assert window_manager.priority == TaskPriority.P1
        assert window_manager.granted_ram_mb == 10.0
    finally:
        await engine.stop()
