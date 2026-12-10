"""Testes da integração do consumidor ``floating_overlay`` (P3) com o estado
real da sessão de overlay (Fase 09.2, §8).

Cobre ``ResourceManagementEngine.update_floating_overlay`` e o endpoint
``POST /api/v1/resources/consumers/floating_overlay/state``: o registro
nasce implementado e INATIVO em ``start()`` e só passa a INITIALIZING /
ACTIVE quando há sessão real de overlay; SUSPENDED mantém o registro
visível com a RAM retida; ENDED volta a INACTIVE com 0 MB; estado
inválido é rejeitado (ValueError no motor, 422 no endpoint). As
concessões da captura e do overlay nunca se misturam: cada consumidor tem
rastreador e revisão próprios.
"""

from __future__ import annotations

import pytest
from httpx import ASGITransport, AsyncClient

from app.main import app
from app.schemas.hardware import HardwareProfileTier
from app.services.resources import resource_manager as singleton_manager
from app.services.resources.resource_manager import ResourceManagementEngine
from tests.test_resources_phase06 import StubMetricsProvider, make_hw_info, make_metrics


@pytest.fixture
def anyio_backend():
    return "asyncio"


def _floating_overlay(registry):
    return next(c for c in registry.list_consumers() if c.module_id == "floating_overlay")


def _generous_engine() -> ResourceManagementEngine:
    """Motor com telemetria folgada: orçamento restante grande o bastante
    para conceder os valores pedidos nos testes (RAM 8192 MB livres,
    VRAM 6144 MB livres)."""
    provider = StubMetricsProvider(
        info=make_hw_info(tier=HardwareProfileTier.BALANCED, cores=8, nvml=True),
        metrics=make_metrics(cpu_pct=20.0, ram_avail_mb=8192.0),
    )
    return ResourceManagementEngine(metrics_provider=provider)


@pytest.mark.anyio
async def test_registry_lists_floating_overlay_as_p3_and_no_legacy_overlay_id():
    """Fase 09.2 (§8.1): a identidade definitiva é ``floating_overlay``
    (P3); o identificador antigo ``overlay`` (P2) foi migrado — não pode
    haver dois consumidores contabilizando o mesmo recurso."""
    engine = _generous_engine()
    try:
        ids = [c.module_id for c in engine.registry.list_consumers()]
        assert "floating_overlay" in ids
        assert "overlay" not in ids
        entry = _floating_overlay(engine.registry)
        assert entry.priority == "P3"
        assert entry.planned_phase == "09"
        assert entry.state == "PLANNED_NOT_IMPLEMENTED"
    finally:
        await engine.stop()


@pytest.mark.anyio
async def test_start_registers_floating_overlay_implemented_and_inactive():
    engine = _generous_engine()
    try:
        await engine.start()
        entry = _floating_overlay(engine.registry)
        assert entry.implemented is True
        assert entry.operational is False
        assert entry.state == "INACTIVE"
        assert entry.requested_ram_mb == 0.0
        assert entry.granted_ram_mb == 0.0
        assert entry.budget_revision == 0
    finally:
        await engine.stop()


@pytest.mark.anyio
async def test_update_initializing_grants_estimated_ram_and_bumps_revision():
    """INITIALIZING CONCEDE a quantia negociada (a estimativa de 50 MiB)
    como condição de admissão, com operational=False — igual à captura."""
    engine = _generous_engine()
    try:
        await engine.start()
        updated = await engine.update_floating_overlay(
            "INITIALIZING", ram_mb=50.0, vram_mb=0.0, session_id="ovl-1", session_generation=1
        )
        assert updated.module_id == "floating_overlay"
        assert updated.operational is False
        assert updated.state == "INITIALIZING"
        assert updated.requested_ram_mb == 50.0
        assert updated.granted_ram_mb == 50.0
        assert updated.budget_revision == 1
        assert engine.floating_overlay_session_id == "ovl-1"
        assert engine.floating_overlay_session_generation == 1
        # ACTIVE mantém a concessão negociada em INITIALIZING.
        active = await engine.update_floating_overlay(
            "ACTIVE", ram_mb=50.0, vram_mb=0.0, session_id="ovl-1", session_generation=1
        )
        assert active.state == "ACTIVE"
        assert active.operational is True
        assert active.granted_ram_mb == 50.0
        # Re-informe idêntico NÃO avança a revisão.
        assert active.budget_revision == 1
    finally:
        await engine.stop()


@pytest.mark.anyio
async def test_update_suspended_keeps_grant_and_ended_releases_it():
    engine = _generous_engine()
    try:
        await engine.start()
        await engine.update_floating_overlay(
            "ACTIVE", ram_mb=50.0, vram_mb=0.0, session_id="ovl-1", session_generation=1
        )
        suspended = await engine.update_floating_overlay(
            "SUSPENDED", session_id="ovl-1", session_generation=1
        )
        assert suspended.state == "SUSPENDED"
        assert suspended.operational is False
        assert suspended.granted_ram_mb == 50.0
        ended = await engine.update_floating_overlay(
            "ENDED", session_id="ovl-1", session_generation=1
        )
        assert ended.state == "INACTIVE"
        assert ended.operational is False
        assert ended.granted_ram_mb == 0.0
        assert ended.requested_ram_mb == 0.0
        assert engine.floating_overlay_session_id is None
    finally:
        await engine.stop()


@pytest.mark.anyio
async def test_update_invalid_state_and_negative_amounts_raise_value_error():
    engine = _generous_engine()
    try:
        await engine.start()
        with pytest.raises(ValueError):
            await engine.update_floating_overlay("RUNNING", ram_mb=50.0)
        with pytest.raises(ValueError):
            await engine.update_floating_overlay("ACTIVE", ram_mb=-1.0)
    finally:
        await engine.stop()


@pytest.mark.anyio
async def test_out_of_order_generation_is_discarded():
    """Transição com geração menor que a última aceita é descartada."""
    engine = _generous_engine()
    try:
        await engine.start()
        await engine.update_floating_overlay(
            "ACTIVE", ram_mb=50.0, vram_mb=0.0, session_id="ovl-1", session_generation=2
        )
        stale = await engine.update_floating_overlay(
            "ACTIVE", ram_mb=999.0, vram_mb=999.0, session_id="ovl-1", session_generation=1
        )
        assert stale.granted_ram_mb == 50.0
        assert stale.session_generation == 2
        assert engine.floating_overlay_session_generation == 2
    finally:
        await engine.stop()


@pytest.mark.anyio
async def test_capture_and_overlay_grants_are_independent():
    """Fase 09.2 (§8): as concessões dos dois consumidores nunca se
    misturam — atualizar um não muda a revisão nem os valores do outro,
    e o total alocado soma os dois."""
    engine = _generous_engine()
    try:
        await engine.start()
        capture = await engine.update_visual_capture(
            "ACTIVE", ram_mb=120.0, vram_mb=100.0, session_id="cap-1", session_generation=1
        )
        overlay = await engine.update_floating_overlay(
            "ACTIVE", ram_mb=50.0, vram_mb=0.0, session_id="ovl-1", session_generation=1
        )
        assert capture.budget_revision == 1
        assert overlay.budget_revision == 1
        assert engine.registry.total_allocated_ram_mb() == 10.0 + 120.0 + 50.0
        # Encerrar o overlay não toca na concessão da captura.
        ended = await engine.update_floating_overlay(
            "ENDED", session_id="ovl-1", session_generation=1
        )
        assert ended.granted_ram_mb == 0.0
        kept = next(
            c for c in engine.registry.list_consumers() if c.module_id == "visual_capture"
        )
        assert kept.state == "ACTIVE"
        assert kept.granted_ram_mb == 120.0
        assert kept.budget_revision == 1
    finally:
        await engine.stop()


# ---------------------------------------------------------------------------
# Endpoint POST /api/v1/resources/consumers/floating_overlay/state
# ---------------------------------------------------------------------------

URL = "/api/v1/resources/consumers/floating_overlay/state"


@pytest.fixture
def _singleton_inactive():
    """Deixa o singleton global no estado de start() (floating_overlay
    INATIVO) e sem orçamento calculado, para a concessão ser determinística
    (sem teto de orçamento, concede o valor pedido)."""
    prev_budget = singleton_manager._last_budget
    prev_session = singleton_manager._floating_overlay_tracker.session_id
    prev_generation = singleton_manager._floating_overlay_tracker.session_generation
    prev_revision = singleton_manager._floating_overlay_tracker.budget_revision
    singleton_manager._last_budget = None
    singleton_manager._floating_overlay_tracker.session_id = None
    singleton_manager._floating_overlay_tracker.session_generation = None
    singleton_manager._floating_overlay_tracker.budget_revision = 0
    singleton_manager.registry.reset()
    singleton_manager.registry.update_consumer(
        "floating_overlay",
        implemented=True,
        operational=False,
        state="INACTIVE",
        requested_ram_mb=0.0,
        granted_ram_mb=0.0,
        requested_vram_mb=0.0,
        granted_vram_mb=0.0,
        budget_revision=0,
    )
    yield
    singleton_manager.registry.reset()
    singleton_manager._last_budget = prev_budget
    singleton_manager._floating_overlay_tracker.session_id = prev_session
    singleton_manager._floating_overlay_tracker.session_generation = prev_generation
    singleton_manager._floating_overlay_tracker.budget_revision = prev_revision


@pytest.mark.anyio
async def test_endpoint_initializing_returns_grant_and_revision(_singleton_inactive, auth_headers):
    transport = ASGITransport(app=app)
    async with AsyncClient(transport=transport, base_url="http://127.0.0.1:8000") as client:
        response = await client.post(
            URL,
            json={
                "state": "INITIALIZING",
                "ram_mb": 50.0,
                "vram_mb": 0.0,
                "session_id": "ovl-9",
                "session_generation": 1,
            },
            headers=auth_headers,
        )
        assert response.status_code == 200
        body = response.json()
        assert body["module_id"] == "floating_overlay"
        assert body["priority"] == "P3"
        assert body["state"] == "INITIALIZING"
        assert body["granted_ram_mb"] == 50.0
        assert body["budget_revision"] == 1
        assert body["session_generation"] == 1


@pytest.mark.anyio
async def test_endpoint_ended_returns_to_inactive(_singleton_inactive, auth_headers):
    transport = ASGITransport(app=app)
    async with AsyncClient(transport=transport, base_url="http://127.0.0.1:8000") as client:
        await client.post(
            URL,
            json={"state": "ACTIVE", "ram_mb": 50.0, "session_id": "ovl-9"},
            headers=auth_headers,
        )
        response = await client.post(URL, json={"state": "ENDED"}, headers=auth_headers)
        assert response.status_code == 200
        body = response.json()
        assert body["state"] == "INACTIVE"
        assert body["granted_ram_mb"] == 0.0


@pytest.mark.anyio
async def test_endpoint_rejects_invalid_state_with_422(_singleton_inactive, auth_headers):
    transport = ASGITransport(app=app)
    async with AsyncClient(transport=transport, base_url="http://127.0.0.1:8000") as client:
        response = await client.post(
            URL, json={"state": "RUNNING", "ram_mb": 50.0}, headers=auth_headers
        )
        assert response.status_code == 422


@pytest.mark.anyio
async def test_endpoint_requires_session_token(_singleton_inactive):
    transport = ASGITransport(app=app)
    async with AsyncClient(transport=transport, base_url="http://127.0.0.1:8000") as client:
        response = await client.post(URL, json={"state": "ACTIVE", "ram_mb": 50.0})
        assert response.status_code == 401
