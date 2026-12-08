"""Testes da integração do consumidor ``visual_capture`` com o estado real
da sessão de captura (Fase 08.1, item 11; item 17 do PDF: "consumidor
inativo → Resource Registry reflete inatividade").

Cobre ``ResourceManagementEngine.update_visual_capture`` e o endpoint
``POST /api/v1/resources/consumers/visual_capture/state``: o registro
nasce INATIVO em ``start()`` e só passa a ACTIVE quando há sessão real;
SUSPENDED mantém o registro visível com a RAM retida; ENDED volta a
INACTIVE com 0 MB; estado inválido é rejeitado (ValueError no motor,
422 no endpoint).
"""

from __future__ import annotations

import pytest
from httpx import ASGITransport, AsyncClient

from app.main import app
from app.schemas.hardware import HardwareProfileTier
from app.schemas.resources import VisualCaptureStateRequest
from app.services.resources import resource_manager as singleton_manager
from app.services.resources.resource_manager import ResourceManagementEngine
from tests.test_resources_phase06 import StubMetricsProvider, make_hw_info, make_metrics


@pytest.fixture
def anyio_backend():
    return "asyncio"


def _visual_capture(registry):
    return next(c for c in registry.list_consumers() if c.module_id == "visual_capture")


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
async def test_start_registers_visual_capture_inactive_with_zero_mb():
    engine = _generous_engine()
    try:
        await engine.start()
        capture = _visual_capture(engine.registry)
        assert capture.implemented is True
        assert capture.operational is False
        assert capture.state == "INACTIVE"
        assert capture.requested_ram_mb == 0.0
        assert capture.granted_ram_mb == 0.0
        assert capture.requested_vram_mb == 0.0
        assert capture.granted_vram_mb == 0.0
        # Só o Window Manager (10 MB) está alocado após o start.
        assert engine.registry.total_allocated_ram_mb() == 10.0
        assert engine.registry.total_allocated_vram_mb() == 0.0
    finally:
        await engine.stop()


@pytest.mark.anyio
async def test_update_active_grants_requested_ram_and_vram():
    engine = _generous_engine()
    try:
        await engine.start()
        updated = await engine.update_visual_capture(
            "ACTIVE", ram_mb=50.0, vram_mb=100.0, session_id="sess-1"
        )
        assert updated.operational is True
        assert updated.state == "ACTIVE"
        assert updated.requested_ram_mb == 50.0
        assert updated.granted_ram_mb == 50.0
        assert updated.requested_vram_mb == 100.0
        assert updated.granted_vram_mb == 100.0
        assert engine.visual_capture_session_id == "sess-1"
        # total_allocated_ram_mb() reflete a concessão (10 MB do Window
        # Manager + 50 MB da captura).
        assert engine.registry.total_allocated_ram_mb() == 60.0
        assert engine.registry.total_allocated_vram_mb() == 100.0
    finally:
        await engine.stop()


@pytest.mark.anyio
async def test_update_active_caps_grant_at_remaining_budget():
    engine = _generous_engine()
    try:
        await engine.start()
        budget = await engine.get_budget()
        # Orçamento restante já desconta os 10 MB do Window Manager.
        remaining = budget.ram.remaining_internal_budget_mb
        assert remaining > 0.0
        updated = await engine.update_visual_capture("ACTIVE", ram_mb=remaining + 5000.0)
        assert updated.state == "ACTIVE"
        assert updated.granted_ram_mb == remaining
        assert engine.registry.total_allocated_ram_mb() == 10.0 + remaining
    finally:
        await engine.stop()


@pytest.mark.anyio
async def test_update_initializing_registers_request_without_grant():
    engine = _generous_engine()
    try:
        await engine.start()
        updated = await engine.update_visual_capture(
            "INITIALIZING", ram_mb=50.0, vram_mb=100.0, session_id="sess-2"
        )
        assert updated.operational is False
        assert updated.state == "INITIALIZING"
        assert updated.requested_ram_mb == 50.0
        assert updated.granted_ram_mb == 0.0
        assert updated.granted_vram_mb == 0.0
        assert engine.registry.total_allocated_ram_mb() == 10.0
    finally:
        await engine.stop()


@pytest.mark.anyio
async def test_update_suspended_keeps_record_visible_with_ram_retained():
    engine = _generous_engine()
    try:
        await engine.start()
        await engine.update_visual_capture("ACTIVE", ram_mb=50.0, vram_mb=100.0, session_id="sess-3")
        suspended = await engine.update_visual_capture("SUSPENDED", session_id="sess-3")
        assert suspended.operational is False
        assert suspended.state == "SUSPENDED"
        # RAM/VRAM retidas enquanto a sessão pausada segue alocada.
        assert suspended.granted_ram_mb == 50.0
        assert suspended.granted_vram_mb == 100.0
        assert engine.registry.total_allocated_ram_mb() == 60.0
        # Retomada volta a ACTIVE sem realocar.
        resumed = await engine.update_visual_capture(
            "ACTIVE", ram_mb=50.0, vram_mb=100.0, session_id="sess-3"
        )
        assert resumed.operational is True
        assert resumed.state == "ACTIVE"
        assert resumed.granted_ram_mb == 50.0
    finally:
        await engine.stop()


@pytest.mark.anyio
async def test_update_ended_returns_to_inactive_with_zero_mb():
    engine = _generous_engine()
    try:
        await engine.start()
        await engine.update_visual_capture("ACTIVE", ram_mb=50.0, vram_mb=100.0, session_id="sess-4")
        ended = await engine.update_visual_capture("ENDED", session_id="sess-4")
        assert ended.operational is False
        assert ended.state == "INACTIVE"
        assert ended.requested_ram_mb == 0.0
        assert ended.granted_ram_mb == 0.0
        assert ended.requested_vram_mb == 0.0
        assert ended.granted_vram_mb == 0.0
        assert engine.visual_capture_session_id is None
        assert engine.registry.total_allocated_ram_mb() == 10.0
        assert engine.registry.total_allocated_vram_mb() == 0.0
    finally:
        await engine.stop()


@pytest.mark.anyio
async def test_update_inactive_clears_grant():
    engine = _generous_engine()
    try:
        await engine.start()
        await engine.update_visual_capture("ACTIVE", ram_mb=50.0, session_id="sess-5")
        inactive = await engine.update_visual_capture("INACTIVE")
        assert inactive.state == "INACTIVE"
        assert inactive.operational is False
        assert inactive.granted_ram_mb == 0.0
        assert engine.registry.total_allocated_ram_mb() == 10.0
    finally:
        await engine.stop()


@pytest.mark.anyio
async def test_update_invalid_state_raises_value_error():
    engine = _generous_engine()
    try:
        await engine.start()
        with pytest.raises(ValueError):
            await engine.update_visual_capture("CAPTURING")
        with pytest.raises(ValueError):
            await engine.update_visual_capture("active")
        with pytest.raises(ValueError):
            await engine.update_visual_capture("")
    finally:
        await engine.stop()


@pytest.mark.anyio
async def test_update_negative_amounts_raise_value_error():
    engine = _generous_engine()
    try:
        await engine.start()
        with pytest.raises(ValueError):
            await engine.update_visual_capture("ACTIVE", ram_mb=-1.0)
        with pytest.raises(ValueError):
            await engine.update_visual_capture("ACTIVE", vram_mb=-5.0)
    finally:
        await engine.stop()


def test_schema_rejects_invalid_state_with_422_payload():
    with pytest.raises(ValueError):
        VisualCaptureStateRequest(state="CAPTURING", ram_mb=50.0)


# ---------------------------------------------------------------------------
# Endpoint POST /api/v1/resources/consumers/visual_capture/state
# ---------------------------------------------------------------------------

URL = "/api/v1/resources/consumers/visual_capture/state"


@pytest.fixture
def _singleton_inactive():
    """Deixa o singleton global no estado de start() (visual_capture
    INATIVO) e sem orçamento calculado, para a concessão ser determinística
    (sem teto de orçamento, concede o valor pedido)."""
    prev_budget = singleton_manager._last_budget
    prev_session = singleton_manager._visual_capture_session_id
    singleton_manager._last_budget = None
    singleton_manager._visual_capture_session_id = None
    singleton_manager.registry.reset()
    singleton_manager.registry.update_consumer(
        "visual_capture",
        implemented=True,
        operational=False,
        state="INACTIVE",
        requested_ram_mb=0.0,
        granted_ram_mb=0.0,
        requested_vram_mb=0.0,
        granted_vram_mb=0.0,
    )
    yield
    singleton_manager.registry.reset()
    singleton_manager._last_budget = prev_budget
    singleton_manager._visual_capture_session_id = prev_session


@pytest.mark.anyio
async def test_endpoint_active_updates_consumer(_singleton_inactive, auth_headers):
    transport = ASGITransport(app=app)
    async with AsyncClient(transport=transport, base_url="http://127.0.0.1:8000") as client:
        response = await client.post(
            URL,
            json={"state": "ACTIVE", "ram_mb": 50.0, "vram_mb": 100.0, "session_id": "sess-http"},
            headers=auth_headers,
        )
    assert response.status_code == 200
    body = response.json()
    assert body["module_id"] == "visual_capture"
    assert body["state"] == "ACTIVE"
    assert body["operational"] is True
    assert body["granted_ram_mb"] == 50.0
    assert body["granted_vram_mb"] == 100.0


@pytest.mark.anyio
async def test_endpoint_ended_returns_to_inactive(_singleton_inactive, auth_headers):
    transport = ASGITransport(app=app)
    async with AsyncClient(transport=transport, base_url="http://127.0.0.1:8000") as client:
        await client.post(
            URL,
            json={"state": "ACTIVE", "ram_mb": 50.0},
            headers=auth_headers,
        )
        response = await client.post(URL, json={"state": "ENDED"}, headers=auth_headers)
    assert response.status_code == 200
    body = response.json()
    assert body["state"] == "INACTIVE"
    assert body["operational"] is False
    assert body["granted_ram_mb"] == 0.0
    assert body["granted_vram_mb"] == 0.0


@pytest.mark.anyio
async def test_endpoint_rejects_invalid_state_with_422(_singleton_inactive, auth_headers):
    transport = ASGITransport(app=app)
    async with AsyncClient(transport=transport, base_url="http://127.0.0.1:8000") as client:
        response = await client.post(
            URL,
            json={"state": "CAPTURING", "ram_mb": 50.0},
            headers=auth_headers,
        )
    assert response.status_code == 422


@pytest.mark.anyio
async def test_endpoint_requires_session_token(_singleton_inactive):
    transport = ASGITransport(app=app)
    async with AsyncClient(transport=transport, base_url="http://127.0.0.1:8000") as client:
        response = await client.post(URL, json={"state": "ACTIVE", "ram_mb": 50.0})
    assert response.status_code == 401


# ---------------------------------------------------------------------------
# Fase 08.3 (item 10 / item 15): descarte de transição atrasada,
# redimensionamento com nova validação de custo e VRAM estimada.
# ---------------------------------------------------------------------------


@pytest.mark.anyio
async def test_stale_ended_from_previous_session_is_discarded():
    """ENDED atrasado da sessão anterior não limpa a sessão mais recente."""
    engine = _generous_engine()
    try:
        await engine.start()
        await engine.update_visual_capture(
            "ACTIVE", ram_mb=50.0, vram_mb=100.0, session_id="sess-old", session_generation=1
        )
        await engine.update_visual_capture(
            "ACTIVE", ram_mb=60.0, vram_mb=100.0, session_id="sess-new", session_generation=2
        )
        # Chega atrasado o encerramento da sessão antiga.
        kept = await engine.update_visual_capture(
            "ENDED", session_id="sess-old", session_generation=1
        )
        assert kept.state == "ACTIVE"
        assert kept.operational is True
        assert kept.granted_ram_mb == 60.0
        assert engine.visual_capture_session_id == "sess-new"
        assert engine.visual_capture_session_generation == 2
    finally:
        await engine.stop()


@pytest.mark.anyio
async def test_out_of_order_generation_is_discarded():
    """Transição com geração menor que a última aceita é descartada."""
    engine = _generous_engine()
    try:
        await engine.start()
        await engine.update_visual_capture(
            "ACTIVE", ram_mb=50.0, vram_mb=100.0, session_id="sess-1", session_generation=2
        )
        stale = await engine.update_visual_capture(
            "ACTIVE", ram_mb=999.0, vram_mb=999.0, session_id="sess-1", session_generation=1
        )
        assert stale.granted_ram_mb == 50.0
        assert stale.granted_vram_mb == 100.0
        assert stale.session_generation == 2
        assert engine.visual_capture_session_generation == 2
    finally:
        await engine.stop()


@pytest.mark.anyio
async def test_resize_above_budget_is_capped_and_below_releases():
    """Redimensionamento revalida o custo: pedir mais é limitado ao teto
    real (sem somar a concessão corrente ao orçamento defasado); pedir
    menos libera a diferença."""
    engine = _generous_engine()
    try:
        await engine.start()
        budget = await engine.get_budget()
        remaining = budget.ram.remaining_internal_budget_mb
        assert remaining > 100.0
        await engine.update_visual_capture("ACTIVE", ram_mb=50.0, session_id="sess-1")
        # Pedido acima do teto real: o teto é o restante (50 MB já
        # concedidos não voltam como folga extra).
        resized = await engine.update_visual_capture(
            "ACTIVE", ram_mb=remaining + 5000.0, session_id="sess-1"
        )
        assert resized.granted_ram_mb == remaining
        assert engine.registry.total_allocated_ram_mb() == 10.0 + remaining
        # Pedido menor: a concessão encolhe e libera a reserva.
        shrunk = await engine.update_visual_capture(
            "ACTIVE", ram_mb=20.0, session_id="sess-1"
        )
        assert shrunk.granted_ram_mb == 20.0
        assert engine.registry.total_allocated_ram_mb() == 30.0
    finally:
        await engine.stop()


@pytest.mark.anyio
async def test_vram_estimated_flag_and_generation_are_recorded():
    engine = _generous_engine()
    try:
        await engine.start()
        updated = await engine.update_visual_capture(
            "ACTIVE",
            ram_mb=50.0,
            vram_mb=12.5,
            session_id="sess-1",
            vram_estimated=True,
            session_generation=3,
        )
        assert updated.vram_estimated is True
        assert updated.session_generation == 3
        assert updated.granted_vram_mb == 12.5
        assert engine.visual_capture_vram_estimated is True
        # Encerramento limpa a marca e a geração.
        ended = await engine.update_visual_capture("ENDED", session_id="sess-1")
        assert ended.vram_estimated is False
        assert ended.session_generation is None
        assert engine.visual_capture_session_generation is None
    finally:
        await engine.stop()


@pytest.mark.anyio
async def test_stream_summary_carries_telemetry_chain_indicators():
    """Item 7: o resumo do stream expõe amostra de hardware, avaliação e
    publicação — a cadeia que o diagnóstico do frontend acompanha."""
    engine = _generous_engine()
    try:
        await engine.start()
        summary = await engine.get_stream_summary()
        assert summary.evaluation_sequence >= 1
        # make_metrics usa sample_sequence=1 e sample_age_seconds=0.1.
        assert summary.last_hardware_sample_sequence == 1
        assert summary.last_hardware_sample_age_seconds == 0.1
        assert summary.last_evaluation_at is not None
        assert summary.last_stream_summary_served_at is not None
    finally:
        await engine.stop()


def test_schema_rejects_negative_session_generation():
    with pytest.raises(ValueError):
        VisualCaptureStateRequest(state="ACTIVE", session_generation=-1)


@pytest.mark.anyio
async def test_endpoint_accepts_optional_estimated_fields(_singleton_inactive, auth_headers):
    transport = ASGITransport(app=app)
    async with AsyncClient(transport=transport, base_url="http://127.0.0.1:8000") as client:
        response = await client.post(
            URL,
            json={
                "state": "ACTIVE",
                "ram_mb": 50.0,
                "vram_mb": 12.5,
                "session_id": "sess-http-2",
                "vram_estimated": True,
                "session_generation": 4,
            },
            headers=auth_headers,
        )
    assert response.status_code == 200
    body = response.json()
    assert body["state"] == "ACTIVE"
    assert body["vram_estimated"] is True
    assert body["session_generation"] == 4
