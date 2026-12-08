"""Testes do registro do Capture Manager como consumidor de recursos.

Fase 08 (itens 16 e 24) / Fase 08.1 (item 11): o Capture Manager (Rust,
desktop) é um consumidor efetivo no Resource Registry — prioridade P2 —
mas o registro nasce INATIVO (0 MB) em ``start()``: sem nenhuma sessão
de captura ativa não há captura consumindo RAM/VRAM. O registro só
passa a ACTIVE quando uma sessão real começa, via
``update_visual_capture``. O Python nunca faz uma segunda captura
independente da mesma janela.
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


def _visual_capture(registry: ResourceRegistry):
    return next(c for c in registry.list_consumers() if c.module_id == "visual_capture")


def test_registry_update_consumer_marks_visual_capture_active():
    registry = ResourceRegistry()
    before = _visual_capture(registry)
    assert before.implemented is False
    assert before.operational is False
    assert before.state == "PLANNED_NOT_IMPLEMENTED"

    updated = registry.update_consumer(
        "visual_capture",
        implemented=True,
        operational=True,
        state="ACTIVE",
        requested_ram_mb=50.0,
        granted_ram_mb=50.0,
    )
    assert updated.implemented is True
    assert updated.operational is True
    assert updated.state == "ACTIVE"
    assert updated.priority == TaskPriority.P2
    assert updated.requested_ram_mb == 50.0
    assert updated.granted_ram_mb == 50.0

    listed = _visual_capture(registry)
    assert listed.state == "ACTIVE"
    assert registry.total_allocated_ram_mb() == 50.0


def test_registry_reset_restores_planned_state():
    registry = ResourceRegistry()
    registry.update_consumer(
        "visual_capture", implemented=True, operational=True, state="ACTIVE"
    )
    registry.reset()
    visual_capture = _visual_capture(registry)
    assert visual_capture.implemented is False
    assert visual_capture.operational is False
    assert visual_capture.state == "PLANNED_NOT_IMPLEMENTED"


@pytest.mark.anyio
async def test_engine_start_registers_visual_capture_inactive():
    engine = ResourceManagementEngine(metrics_provider=_FailingMetrics())
    try:
        await engine.start()
        capture = _visual_capture(engine.registry)
        assert capture.implemented is True
        assert capture.operational is False
        assert capture.state == "INACTIVE"
        assert capture.priority == TaskPriority.P2
        assert capture.requested_ram_mb == 0.0
        assert capture.granted_ram_mb == 0.0
        assert capture.requested_vram_mb == 0.0
        assert capture.granted_vram_mb == 0.0
        # Sem sessão de captura, nada é alocado ao consumidor.
        assert engine.registry.total_allocated_ram_mb() == 10.0  # só o Window Manager
        # O Window Manager continua registrado (Fase 07.1).
        window_manager = next(
            c for c in engine.registry.list_consumers() if c.module_id == "window_manager"
        )
        assert window_manager.state == "ACTIVE"
        assert window_manager.granted_ram_mb == 10.0
    finally:
        await engine.stop()
