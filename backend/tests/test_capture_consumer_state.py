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
async def test_update_initializing_grants_negotiated_amount():
    """Fase 08.4 (item 7): INITIALIZING CONCEDE a quantia negociada
    (limitada ao orçamento restante) — a concessão vale como condição de
    admissão desde INITIALIZING até ACTIVE, com operational=False (a
    sessão ainda não está capturando). Um INITIALIZING com concessão zero
    NÃO é "sem concessão": é o orçamento esgotado (limite real de 0 MB)."""
    engine = _generous_engine()
    try:
        await engine.start()
        updated = await engine.update_visual_capture(
            "INITIALIZING", ram_mb=50.0, vram_mb=100.0, session_id="sess-2"
        )
        assert updated.operational is False
        assert updated.state == "INITIALIZING"
        assert updated.requested_ram_mb == 50.0
        assert updated.granted_ram_mb == 50.0
        assert updated.requested_vram_mb == 100.0
        assert updated.granted_vram_mb == 100.0
        # A reserva já conta no total alocado durante a admissão.
        assert engine.registry.total_allocated_ram_mb() == 60.0
        assert engine.registry.total_allocated_vram_mb() == 100.0
        # ACTIVE mantém a concessão negociada em INITIALIZING.
        active = await engine.update_visual_capture(
            "ACTIVE", ram_mb=50.0, vram_mb=100.0, session_id="sess-2"
        )
        assert active.state == "ACTIVE"
        assert active.granted_ram_mb == 50.0
        assert active.granted_vram_mb == 100.0
    finally:
        await engine.stop()


@pytest.mark.anyio
async def test_update_initializing_caps_grant_at_remaining_budget():
    """Fase 08.4 (item 7): a concessão em INITIALIZING é limitada ao
    orçamento restante — pedir acima do teto não admite mais do que há."""
    engine = _generous_engine()
    try:
        await engine.start()
        budget = await engine.get_budget()
        remaining = budget.ram.remaining_internal_budget_mb
        assert remaining > 0.0
        updated = await engine.update_visual_capture(
            "INITIALIZING", ram_mb=remaining + 5000.0, session_id="sess-2b"
        )
        assert updated.state == "INITIALIZING"
        assert updated.granted_ram_mb == remaining
        assert engine.registry.total_allocated_ram_mb() == 10.0 + remaining
    finally:
        await engine.stop()


@pytest.mark.anyio
async def test_update_initializing_then_ended_releases_reservation():
    """Fase 08.4 (item 7): INITIALIZING seguido de ENDED libera a reserva
    negociada (o início recusado/falho não vaza orçamento)."""
    engine = _generous_engine()
    try:
        await engine.start()
        await engine.update_visual_capture(
            "INITIALIZING", ram_mb=50.0, vram_mb=100.0, session_id="sess-2c"
        )
        assert engine.registry.total_allocated_ram_mb() == 60.0
        ended = await engine.update_visual_capture("ENDED", session_id="sess-2c")
        assert ended.state == "INACTIVE"
        assert ended.granted_ram_mb == 0.0
        assert ended.granted_vram_mb == 0.0
        assert engine.registry.total_allocated_ram_mb() == 10.0
        assert engine.registry.total_allocated_vram_mb() == 0.0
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
    prev_session = singleton_manager._visual_capture_tracker.session_id
    prev_generation = singleton_manager._visual_capture_tracker.session_generation
    prev_revision = singleton_manager._visual_capture_tracker.budget_revision
    singleton_manager._last_budget = None
    singleton_manager._visual_capture_tracker.session_id = None
    singleton_manager._visual_capture_tracker.session_generation = None
    singleton_manager._visual_capture_tracker.budget_revision = 0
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
        budget_revision=0,
    )
    yield
    singleton_manager.registry.reset()
    singleton_manager._last_budget = prev_budget
    singleton_manager._visual_capture_tracker.session_id = prev_session
    singleton_manager._visual_capture_tracker.session_generation = prev_generation
    singleton_manager._visual_capture_tracker.budget_revision = prev_revision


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

# ---------------------------------------------------------------------------
# Fase 08.4 (item 7.2): ordenação por revisão da concessão (budget_revision)
# e concessão em INITIALIZING como condição de admissão.
# ---------------------------------------------------------------------------


@pytest.mark.anyio
async def test_budget_revision_starts_at_zero_and_bumps_on_grant_change():
    """A revisão começa em 0 (nada cunhado) e só avança quando a concessão
    muda — é ela que o frontend repassa ao Rust para ordenar concessões."""
    engine = _generous_engine()
    try:
        await engine.start()
        assert engine.visual_capture_budget_revision == 0
        assert _visual_capture(engine.registry).budget_revision == 0
        first = await engine.update_visual_capture(
            "INITIALIZING", ram_mb=50.0, vram_mb=100.0, session_id="sess-r1"
        )
        assert first.budget_revision == 1
        assert engine.visual_capture_budget_revision == 1
        # ACTIVE com os mesmos valores e a mesma sessão: sem mudança, sem bump.
        active = await engine.update_visual_capture(
            "ACTIVE", ram_mb=50.0, vram_mb=100.0, session_id="sess-r1"
        )
        assert active.budget_revision == 1
        assert engine.visual_capture_budget_revision == 1
        # Pedido maior: a concessão muda → revisão avança.
        bigger = await engine.update_visual_capture(
            "ACTIVE", ram_mb=60.0, vram_mb=100.0, session_id="sess-r1"
        )
        assert bigger.budget_revision == 2
        assert bigger.granted_ram_mb == 60.0
    finally:
        await engine.stop()


@pytest.mark.anyio
async def test_budget_revision_stable_on_identical_re_report():
    """Re-informe idêntico (mesma sessão, mesmos valores) mantém a revisão
    — o frontend não reaplica o mesmo orçamento e o Rust não recebe
    concessões "novas" sem conteúdo novo."""
    engine = _generous_engine()
    try:
        await engine.start()
        first = await engine.update_visual_capture(
            "ACTIVE", ram_mb=50.0, vram_mb=100.0, session_id="sess-r2", session_generation=3
        )
        assert first.budget_revision == 1
        for _ in range(3):
            again = await engine.update_visual_capture(
                "ACTIVE", ram_mb=50.0, vram_mb=100.0, session_id="sess-r2", session_generation=3
            )
            assert again.budget_revision == 1
            assert again.granted_ram_mb == 50.0
        assert engine.visual_capture_budget_revision == 1
    finally:
        await engine.stop()


@pytest.mark.anyio
async def test_budget_revision_bumps_on_release_and_new_session():
    """A liberação (ENDED → 0 MB) e uma sessão nova incrementam a revisão:
    uma concessão antiga nunca parece corrente depois delas."""
    engine = _generous_engine()
    try:
        await engine.start()
        await engine.update_visual_capture(
            "ACTIVE", ram_mb=50.0, vram_mb=100.0, session_id="sess-r3", session_generation=1
        )
        assert engine.visual_capture_budget_revision == 1
        ended = await engine.update_visual_capture("ENDED", session_id="sess-r3")
        assert ended.budget_revision == 2
        assert ended.granted_ram_mb == 0.0
        assert engine.visual_capture_budget_revision == 2
        # Nova sessão, mesmo pedido: a sessão mudou → revisão avança.
        new_session = await engine.update_visual_capture(
            "INITIALIZING", ram_mb=50.0, vram_mb=100.0, session_id="sess-r4", session_generation=1
        )
        assert new_session.budget_revision == 3
        assert new_session.granted_ram_mb == 50.0
    finally:
        await engine.stop()


@pytest.mark.anyio
async def test_budget_revision_carried_in_consumer_entry_response():
    """A resposta da entrada do consumidor carrega a identidade necessária
    para o frontend repassar ao Rust: session id/generation e revisão."""
    engine = _generous_engine()
    try:
        await engine.start()
        updated = await engine.update_visual_capture(
            "INITIALIZING",
            ram_mb=50.0,
            vram_mb=100.0,
            session_id="sess-r5",
            session_generation=7,
        )
        assert updated.state == "INITIALIZING"
        assert updated.granted_ram_mb == 50.0
        assert updated.granted_vram_mb == 100.0
        assert updated.session_generation == 7
        assert updated.budget_revision == 1
        assert engine.visual_capture_session_id == "sess-r5"
        assert engine.visual_capture_session_generation == 7
    finally:
        await engine.stop()


@pytest.mark.anyio
async def test_endpoint_initializing_returns_grant_and_revision(
    _singleton_inactive, auth_headers
):
    """O endpoint devolve a concessão negociada em INITIALIZING com a
    revisão — é essa resposta que o frontend usa para admitir a captura."""
    transport = ASGITransport(app=app)
    async with AsyncClient(transport=transport, base_url="http://127.0.0.1:8000") as client:
        response = await client.post(
            URL,
            json={
                "state": "INITIALIZING",
                "ram_mb": 50.0,
                "vram_mb": 100.0,
                "session_id": "sess-http-r",
                "session_generation": 2,
            },
            headers=auth_headers,
        )
    assert response.status_code == 200
    body = response.json()
    assert body["state"] == "INITIALIZING"
    assert body["operational"] is False
    assert body["granted_ram_mb"] == 50.0
    assert body["granted_vram_mb"] == 100.0
    assert body["session_generation"] == 2
    assert body["budget_revision"] == 1
