from __future__ import annotations

import asyncio
from datetime import datetime, timezone
import pytest
from httpx import ASGITransport, AsyncClient
from app.main import app
from app.schemas.hardware import (
    AdvancedCPUInfo,
    AdvancedCPUMetrics,
    AdvancedRAMMetrics,
    CapabilityState,
    CUDACapabilitiesInfo,
    GPUAdapterInfo,
    GPUAdapterMetrics,
    GPUAdapterType,
    HardwareInfoResponse,
    HardwareMetricsResponse,
    HardwareProfileAssessment,
    HardwareProfileTier,
    NexaProcessMemoryBreakdown,
    PowerBatteryMetrics,
    StorageMetrics,
    ThermalDiagnostics,
    ThermalSensorReading,
)
from app.schemas.resources import (
    OperationalProfileId,
    ProfileSelectionMode,
    ProfileSelectRequest,
    ResourceOperationalState,
    TaskPriority,
)
from app.services.resources.resource_manager import ResourceManagementEngine
from app.services.resources.workload_scheduler import (
    BackpressureRejectedError,
    InvalidTaskEstimateError,
    WorkloadScheduler,
)


@pytest.fixture
def anyio_backend():
    return 'asyncio'

class FakeClock:
    def __init__(self, start: float = 100.0) -> None:
        self.now = start

    def __call__(self) -> float:
        return self.now

    def advance(self, seconds: float) -> None:
        self.now += seconds

def make_hw_info(tier: HardwareProfileTier = HardwareProfileTier.BALANCED, cores: int = 8, nvml: bool = True) -> HardwareInfoResponse:
    now = datetime.now(timezone.utc)
    return HardwareInfoResponse(
        discovered_at=now,
        discovery_duration_ms=12.5,
        cpu=AdvancedCPUInfo(vendor="GenuineIntel", model="Test CPU", architecture="x86_64", physical_cores=4, logical_cores=cores, max_freq_mhz=3600.0),
        gpus=[
            GPUAdapterInfo(
                adapter_id="gpu-0",
                name="Test RTX",
                vendor="NVIDIA",
                adapter_type=GPUAdapterType.DEDICATED,
                driver_version="550.0",
                dedicated_vram_bytes=8192 * 1024 * 1024,
                dedicated_vram_mb=8192.0,
                provider="nvml" if nvml else "unavailable",
                state=CapabilityState.AVAILABLE if nvml else CapabilityState.UNAVAILABLE,
                inference_candidate=nvml,
            )
        ],
        primary_gpu_id="gpu-0",
        ram_total_bytes=16384 * 1024 * 1024,
        ram_total_mb=16384.0,
        storage_volumes=[],
        cuda=CUDACapabilitiesInfo(
            state=CapabilityState.AVAILABLE if nvml else CapabilityState.UNAVAILABLE,
            nvidia_gpu_detected=nvml,
            nvidia_driver_available=nvml,
            driver_version="550.0" if nvml else None,
            nvml_operational=nvml,
            cuda_driver_compatible=nvml,
            cuda_toolkit_installed=nvml,
            inference_runtime_available=nvml,
            validation_note="test",
        ),
        profile=HardwareProfileAssessment(
            tier=tier,
            ram_total_gb=16.0,
            dedicated_vram_gb=8.0 if nvml else None,
            primary_gpu_name="Test RTX" if nvml else None,
            bottlenecks=[],
            guidance="Test",
        ),
    )

def make_metrics(
    *,
    cpu_pct: float = 25.0,
    ram_total_mb: float = 16384.0,
    ram_avail_mb: float = 8192.0,
    vram_total_mb: float | None = 8192.0,
    vram_used_mb: float | None = 2048.0,
    gpu_temp: float | None = 55.0,
    throttling: bool = False,
    on_ac: bool | None = True,
    battery_pct: float | None = 95.0,
    is_stale: bool = False,
) -> HardwareMetricsResponse:
    now = datetime.now(timezone.utc)
    ram_used = max(0.0, ram_total_mb - ram_avail_mb)
    ram_pct = round((ram_used / ram_total_mb) * 100.0, 2) if ram_total_mb > 0 else 0.0
    gpu_state = CapabilityState.AVAILABLE if vram_total_mb is not None else CapabilityState.UNAVAILABLE
    vram_avail = (vram_total_mb - (vram_used_mb or 0.0)) if vram_total_mb is not None else None
    return HardwareMetricsResponse(
        timestamp=now,
        sample_sequence=1,
        sample_age_seconds=0.1,
        is_stale=is_stale,
        primary_gpu_id="gpu-0",
        cpu=AdvancedCPUMetrics(
            usage_percent=cpu_pct,
            per_core_percent=[cpu_pct],
            current_freq_mhz=3200.0,
            max_freq_mhz=3600.0,
            temperature_celsius=None,
            temperature_state=CapabilityState.UNAVAILABLE,
            throttling=False,
            throttling_state=CapabilityState.AVAILABLE,
        ),
        ram=AdvancedRAMMetrics(
            total_bytes=int(ram_total_mb * 1024 * 1024),
            available_bytes=int(ram_avail_mb * 1024 * 1024),
            used_bytes=int(ram_used * 1024 * 1024),
            usage_percent=ram_pct,
            total_mb=ram_total_mb,
            available_mb=ram_avail_mb,
            used_mb=ram_used,
            swap_total_bytes=0,
            swap_used_bytes=0,
            swap_usage_percent=0.0,
            memory_pressure="low" if ram_avail_mb > 3000 else "high",
            nexa_processes=NexaProcessMemoryBreakdown(
                python_backend_rss_bytes=180 * 1024 * 1024,
                python_backend_rss_mb=180.0,
                webview_processes_count=1,
                nexa_aggregate_rss_bytes=220 * 1024 * 1024,
                nexa_aggregate_rss_mb=220.0,
                attribution_note="test",
            ),
        ),
        gpus=[
            GPUAdapterMetrics(
                adapter_id="gpu-0",
                name="Test RTX",
                vendor="NVIDIA",
                adapter_type=GPUAdapterType.DEDICATED,
                provider="nvml" if vram_total_mb is not None else "unavailable",
                state=gpu_state,
                state_reason=None if vram_total_mb is not None else "NVML ausente",
                vram_total_mb=vram_total_mb,
                vram_used_mb=vram_used_mb,
                vram_available_mb=vram_avail,
                gpu_utilization_percent=30.0 if vram_total_mb is not None else None,
                temperature_celsius=gpu_temp,
                throttling=throttling,
                throttle_reasons=["thermal"] if throttling else [],
                metric_states={"vram": gpu_state},
            )
        ],
        storage=StorageMetrics(volumes=[], io_state=CapabilityState.UNAVAILABLE),
        thermal=ThermalDiagnostics(
            sampled_at=now,
            sampling_interval_seconds=1.0,
            is_stale=is_stale,
            throttling_detected=throttling,
            sensors=[
                ThermalSensorReading(
                    sensor_id="gpu-0-temp",
                    label="GPU Core",
                    component="gpu",
                    source_type="gpu_core",
                    state=CapabilityState.AVAILABLE,
                    temperature_celsius=gpu_temp,
                    provider="nvml",
                )
            ] if gpu_temp is not None else [],
        ),
        power=PowerBatteryMetrics(
            state=CapabilityState.AVAILABLE if on_ac is not None else CapabilityState.UNAVAILABLE,
            on_ac_power=on_ac,
            battery_present=True,
            battery_percent=battery_pct,
            power_plan="Equilibrado",
            provider="windows_power",
        ),
        profile=HardwareProfileAssessment(
            tier=HardwareProfileTier.BALANCED,
            ram_total_gb=ram_total_mb / 1024.0,
            dedicated_vram_gb=(vram_total_mb / 1024.0) if vram_total_mb else None,
            primary_gpu_name="Test RTX",
            bottlenecks=[],
            guidance="Test",
        ),
    )

class StubMetricsProvider:
    def __init__(self, info: HardwareInfoResponse, metrics: HardwareMetricsResponse) -> None:
        self.info = info
        self.metrics = metrics

    def get_hardware_info(self) -> HardwareInfoResponse:
        return self.info

    async def get_hardware_metrics(self) -> HardwareMetricsResponse:
        return self.metrics
@pytest.mark.anyio
async def test_ram_and_vram_budget_separation_and_8gb_limit() -> None:
    clock = FakeClock(100.0)
    provider = StubMetricsProvider(
        info=make_hw_info(tier=HardwareProfileTier.LOW, cores=4, nvml=False),
        metrics=make_metrics(ram_total_mb=8192.0, ram_avail_mb=2000.0, vram_total_mb=None, vram_used_mb=None),
    )
    engine = ResourceManagementEngine(clock=clock, metrics_provider=provider)
    await engine.start()
    try:
        budget = await engine.get_budget()
        assert budget.ram.windows_reserve_mb == 1536.0
        assert budget.ram.nexa_additional_budget_mb == 464.0
        assert budget.ram.can_allocate_heavy is False
        assert budget.vram.available is False
        assert budget.vram.conservative_policy_active is True
    finally:
        await engine.stop()

@pytest.mark.anyio
async def test_hysteresis_anti_oscillation_and_emergency_bypass() -> None:
    clock = FakeClock(100.0)
    provider = StubMetricsProvider(
        info=make_hw_info(tier=HardwareProfileTier.HIGH, cores=8, nvml=True),
        metrics=make_metrics(cpu_pct=20.0, ram_avail_mb=9000.0),
    )
    engine = ResourceManagementEngine(clock=clock, metrics_provider=provider)
    await engine.start()
    try:
        st0 = await engine.get_status()
        assert st0.effective_profile == OperationalProfileId.HIGH

        provider.metrics = make_metrics(cpu_pct=92.0, ram_avail_mb=9000.0)
        for _ in range(5):
            clock.advance(1.0)
            st_hold = await engine.evaluate_once()
        assert st_hold.effective_profile == OperationalProfileId.HIGH

        clock.advance(6.0)
        st_reduced = await engine.evaluate_once()
        assert st_reduced.effective_profile == OperationalProfileId.BALANCED

        provider.metrics = make_metrics(cpu_pct=40.0, ram_avail_mb=700.0)
        clock.advance(1.0)
        st_crit = await engine.evaluate_once()
        assert st_crit.operational_state == ResourceOperationalState.CRITICAL
        assert st_crit.effective_profile == OperationalProfileId.MINIMAL
        assert st_crit.optional_workloads_paused is True
    finally:
        await engine.stop()

@pytest.mark.anyio
async def test_scheduler_priority_backpressure_and_cancellation() -> None:
    sched = WorkloadScheduler(max_queue_size=4, max_concurrency=1)
    gate = asyncio.Event()
    order: list[str] = []

    async def blocking_job() -> str:
        await gate.wait()
        order.append("blocker")
        return "ok"

    async def named_job(label: str) -> str:
        order.append(label)
        return label

    _, f_block = sched.submit("block", blocking_job, priority=TaskPriority.P2)
    _, f_low = sched.submit("p4", lambda: named_job("P4"), priority=TaskPriority.P4)
    id_cancel, f_cancel = sched.submit("p3-cancel", lambda: named_job("P3"), priority=TaskPriority.P3)
    _, f_high = sched.submit("p1", lambda: named_job("P1"), priority=TaskPriority.P1)
    _, f_extra = sched.submit("p2", lambda: named_job("P2"), priority=TaskPriority.P2)

    with pytest.raises(BackpressureRejectedError):
        sched.submit("overflow", lambda: named_job("overflow"), priority=TaskPriority.P2)

    assert sched.cancel(id_cancel) is True
    gate.set()
    await asyncio.gather(f_block, f_low, f_high, f_extra)
    assert f_cancel.cancelled()
    assert order == ["blocker", "P1", "P2", "P4"]
    await sched.shutdown()

@pytest.mark.anyio
async def test_resources_api_endpoints_contract() -> None:
    from app.services.resources import resource_manager
    orig_provider = resource_manager._metrics_provider
    resource_manager._metrics_provider = StubMetricsProvider(
        info=make_hw_info(tier=HardwareProfileTier.BALANCED, cores=8, nvml=True),
        metrics=make_metrics(cpu_pct=20.0, ram_avail_mb=8192.0),
    )
    await resource_manager.start()
    try:
        transport = ASGITransport(app=app)
        async with AsyncClient(transport=transport, base_url="http://127.0.0.1:8000") as client:
            r_status = await client.get("/api/v1/resources/status")
            assert r_status.status_code == 200
            body = r_status.json()
            assert body["contract_version"] == "0.7.1"
            assert "effective_profile" in body

            r_budget = await client.get("/api/v1/resources/budget")
            assert r_budget.status_code == 200
            assert "ram" in r_budget.json() and "vram" in r_budget.json()

            r_profiles = await client.get("/api/v1/resources/profiles")
            assert r_profiles.status_code == 200
            assert len(r_profiles.json()["profiles"]) == 6

            r_select = await client.post(
                "/api/v1/resources/profile/select",
                json=ProfileSelectRequest(
                    mode=ProfileSelectionMode.MANUAL,
                    profile=OperationalProfileId.LOW,
                ).model_dump(),
            )
            assert r_select.status_code == 200

            r_pause = await client.post("/api/v1/resources/pause")
            assert r_pause.status_code == 200
            assert r_pause.json()["optional_workloads_paused"] is True

            r_resume = await client.post("/api/v1/resources/resume")
            assert r_resume.status_code == 200
            assert r_resume.json()["optional_workloads_paused"] is False

            r_dec = await client.get("/api/v1/resources/decisions")
            assert r_dec.status_code == 200
            assert r_dec.json()["total_recorded"] >= 2

            r_work = await client.get("/api/v1/resources/workloads")
            assert r_work.status_code == 200
            assert len(r_work.json()["consumers"]) == 8

            r_diag = await client.get("/api/v1/resources/diagnostics")
            assert r_diag.status_code == 200
            assert len(r_diag.json()["safety_guarantees"]) == 4
    finally:
        await resource_manager.stop()
        resource_manager._metrics_provider = orig_provider


# ---------------------------------------------------------------------------
# Fase 06.2 — garantias operacionais do Workload Scheduler (item 9/10)
# ---------------------------------------------------------------------------

async def _never() -> str:
    await asyncio.sleep(3600)
    return "never"


@pytest.mark.anyio
async def test_scheduler_p0_saturation_limit_respected() -> None:
    sched = WorkloadScheduler(max_queue_size=16, max_concurrency=1, max_p0_concurrency=1)
    gate = asyncio.Event()

    async def blocking_p0() -> str:
        await gate.wait()
        return "p0-block"

    _, f0 = sched.submit("p0-block", blocking_p0, priority=TaskPriority.P0)
    sched.submit("p0-1", lambda: _never(), priority=TaskPriority.P0)
    sched.submit("p0-2", lambda: _never(), priority=TaskPriority.P0)
    assert sched.snapshot().queue_by_priority["P0"] == 2
    with pytest.raises(BackpressureRejectedError):
        sched.submit("p0-3", lambda: _never(), priority=TaskPriority.P0)
    gate.set()
    await f0
    await sched.shutdown()


@pytest.mark.anyio
async def test_scheduler_insufficient_ram_rejects_task() -> None:
    sched = WorkloadScheduler(max_queue_size=16, max_concurrency=1)
    sched.update_budget_limits(available_ram_budget_mb=100.0, available_vram_budget_mb=None)
    with pytest.raises(BackpressureRejectedError):
        sched.submit("heavy", lambda: _never(), priority=TaskPriority.P2, estimated_ram_mb=500.0)
    assert sched.snapshot().admission_denied_tasks == 1
    assert sched.snapshot().reserved_ram_mb == 0.0
    await sched.shutdown()


@pytest.mark.anyio
async def test_scheduler_unknown_ram_conservative_policy() -> None:
    sched = WorkloadScheduler(max_queue_size=16, max_concurrency=1)
    # Sem orçamento conhecido: carga pesada rejeitada, carga leve admitida.
    with pytest.raises(BackpressureRejectedError):
        sched.submit("heavy", lambda: _never(), priority=TaskPriority.P2, estimated_ram_mb=512.0)
    _, fut = sched.submit("light", lambda: _never(), priority=TaskPriority.P2, estimated_ram_mb=100.0)
    assert sched.snapshot().reserved_ram_mb == 100.0
    await sched.shutdown()
    assert fut.cancelled()


@pytest.mark.anyio
async def test_scheduler_unknown_vram_rejects_gpu_load() -> None:
    sched = WorkloadScheduler(max_queue_size=16, max_concurrency=1)
    sched.update_budget_limits(available_ram_budget_mb=4096.0, available_vram_budget_mb=None)
    with pytest.raises(BackpressureRejectedError):
        sched.submit("gpu", lambda: _never(), priority=TaskPriority.P2, estimated_vram_mb=512.0)
    assert sched.snapshot().admission_denied_tasks == 1
    await sched.shutdown()


@pytest.mark.anyio
async def test_scheduler_simultaneous_reservations_no_overcommit() -> None:
    sched = WorkloadScheduler(max_queue_size=16, max_concurrency=1)
    sched.update_budget_limits(available_ram_budget_mb=300.0, available_vram_budget_mb=None)
    gate = asyncio.Event()

    async def blocker() -> str:
        await gate.wait()
        return "block"

    _, f_block = sched.submit("block", blocker, priority=TaskPriority.P2, estimated_ram_mb=200.0)
    # Segunda reserva de 200 MB não cabe nos 100 MB livres restantes.
    with pytest.raises(BackpressureRejectedError):
        sched.submit("second", lambda: _never(), priority=TaskPriority.P2, estimated_ram_mb=200.0)
    assert sched.snapshot().reserved_ram_mb == 200.0
    gate.set()
    await f_block
    assert sched.snapshot().reserved_ram_mb == 0.0
    await sched.shutdown()


@pytest.mark.anyio
async def test_scheduler_cancel_releases_reservation() -> None:
    sched = WorkloadScheduler(max_queue_size=16, max_concurrency=1)
    gate = asyncio.Event()

    async def blocker() -> str:
        await gate.wait()
        return "block"

    _, f_block = sched.submit("block", blocker, priority=TaskPriority.P2, estimated_ram_mb=100.0)
    id_q, f_q = sched.submit("queued", lambda: _never(), priority=TaskPriority.P2, estimated_ram_mb=150.0)
    assert sched.snapshot().reserved_ram_mb == 250.0
    assert sched.cancel(id_q) is True
    assert sched.snapshot().reserved_ram_mb == 100.0
    assert f_q.cancelled()
    gate.set()
    await f_block
    await sched.shutdown()


@pytest.mark.anyio
async def test_scheduler_timeout_releases_reservation() -> None:
    sched = WorkloadScheduler(max_queue_size=16, max_concurrency=1)
    sched.update_budget_limits(available_ram_budget_mb=4096.0, available_vram_budget_mb=None)

    async def slow() -> str:
        await asyncio.sleep(5)
        return "slow"

    _, fut = sched.submit("slow", slow, priority=TaskPriority.P2, timeout_seconds=0.05, estimated_ram_mb=120.0)
    assert sched.snapshot().reserved_ram_mb == 120.0
    with pytest.raises(TimeoutError):
        await fut
    assert sched.snapshot().reserved_ram_mb == 0.0
    assert sched.snapshot().timed_out_tasks == 1
    await sched.shutdown()


@pytest.mark.anyio
async def test_scheduler_failure_releases_reservation() -> None:
    sched = WorkloadScheduler(max_queue_size=16, max_concurrency=1)

    async def boom() -> str:
        raise RuntimeError("falha sintética")

    _, fut = sched.submit("boom", boom, priority=TaskPriority.P2, estimated_ram_mb=80.0)
    with pytest.raises(RuntimeError, match="falha sintética"):
        await fut
    assert sched.snapshot().reserved_ram_mb == 0.0
    await sched.shutdown()


@pytest.mark.anyio
async def test_scheduler_pause_cancels_optional_once() -> None:
    sched = WorkloadScheduler(max_queue_size=16, max_concurrency=1)
    gate = asyncio.Event()

    async def optional_job() -> str:
        await gate.wait()
        return "opt"

    id_opt, f_opt = sched.submit("opt", optional_job, priority=TaskPriority.P3)
    await asyncio.sleep(0)
    assert sched.cancel(id_opt) is True
    assert sched.snapshot().cancelled_tasks == 1
    # Segunda tentativa de cancelamento (via pausa) não conta de novo.
    sched.set_accepting_optional(False)
    assert sched.snapshot().cancelled_tasks == 1
    gate.set()
    await sched.shutdown()


@pytest.mark.anyio
async def test_scheduler_init_during_execution_rejected_and_restart_works() -> None:
    sched = WorkloadScheduler(max_queue_size=16, max_concurrency=1)
    gate = asyncio.Event()

    async def blocker() -> str:
        await gate.wait()
        return "block"

    _, f_block = sched.submit("block", blocker, priority=TaskPriority.P2)
    await asyncio.sleep(0)
    with pytest.raises(RuntimeError):
        sched.initialize()
    gate.set()
    await f_block
    await sched.shutdown()
    assert sched.snapshot().lifecycle_state.value == "STOPPED"
    # Novo ciclo funcional após encerramento efetivo.
    sched.initialize()
    _, fut = sched.submit("after", lambda: _never(), priority=TaskPriority.P2)
    assert sched.snapshot().lifecycle_state.value == "RUNNING"
    await sched.shutdown()
    assert fut.cancelled()


@pytest.mark.anyio
async def test_scheduler_shutdown_idempotent() -> None:
    sched = WorkloadScheduler(max_queue_size=16, max_concurrency=1)
    await sched.shutdown()
    await sched.shutdown()
    assert sched.snapshot().lifecycle_state.value == "STOPPED"
    with pytest.raises(BackpressureRejectedError):
        sched.submit("x", lambda: _never(), priority=TaskPriority.P2)


@pytest.mark.anyio
async def test_scheduler_p4_starvation_progress_under_admissible_load() -> None:
    clock = FakeClock(100.0)
    sched = WorkloadScheduler(max_queue_size=16, max_concurrency=1, aging_threshold_seconds=0.25, clock=clock)
    gate = asyncio.Event()
    order: list[str] = []

    async def blocker() -> str:
        await gate.wait()
        order.append("blocker")
        return "block"

    async def named(label: str) -> str:
        order.append(label)
        return label

    _, f_block = sched.submit("block", blocker, priority=TaskPriority.P2)
    _, f_p3a = sched.submit("p3a", lambda: named("P3a"), priority=TaskPriority.P3)
    _, f_p3b = sched.submit("p3b", lambda: named("P3b"), priority=TaskPriority.P3)
    _, f_p4 = sched.submit("p4", lambda: named("P4"), priority=TaskPriority.P4)
    clock.advance(1.0)
    gate.set()
    await asyncio.gather(f_block, f_p3a, f_p3b, f_p4)
    assert order == ["blocker", "P4", "P3a", "P3b"]
    await sched.shutdown()


@pytest.mark.anyio
async def test_scheduler_invalid_estimates_structured_rejection() -> None:
    sched = WorkloadScheduler(max_queue_size=16, max_concurrency=1)
    for bad in (-10.0, float("nan"), float("inf")):
        with pytest.raises(InvalidTaskEstimateError):
            sched.submit("bad", lambda: _never(), priority=TaskPriority.P2, estimated_ram_mb=bad)
        with pytest.raises(InvalidTaskEstimateError):
            sched.submit("bad", lambda: _never(), priority=TaskPriority.P2, estimated_vram_mb=bad)
    assert sched.snapshot().queued_tasks == 0
    assert sched.snapshot().reserved_ram_mb == 0.0
    with pytest.raises(ValueError):
        sched.update_budget_limits(available_ram_budget_mb=-5.0, available_vram_budget_mb=None)
    await sched.shutdown()


@pytest.mark.anyio
async def test_scheduler_budget_reduction_reevaluates_queue() -> None:
    sched = WorkloadScheduler(max_queue_size=16, max_concurrency=1)
    sched.update_budget_limits(available_ram_budget_mb=4096.0, available_vram_budget_mb=None)
    gate = asyncio.Event()

    async def blocker() -> str:
        await gate.wait()
        return "block"

    _, f_block = sched.submit("block", blocker, priority=TaskPriority.P2, estimated_ram_mb=100.0)
    _, f_q = sched.submit("queued", lambda: _never(), priority=TaskPriority.P2, estimated_ram_mb=300.0)
    assert sched.snapshot().queued_tasks == 1
    # Orçamento cai para 150 MB: a tarefa enfileirada de 300 MB não cabe mais.
    sched.update_budget_limits(available_ram_budget_mb=150.0, available_vram_budget_mb=None)
    assert sched.snapshot().queued_tasks == 0
    assert f_q.cancelled()
    assert sched.snapshot().reserved_ram_mb == 100.0
    gate.set()
    await f_block
    await sched.shutdown()


@pytest.mark.anyio
async def test_manual_profile_under_emergency_is_restricted() -> None:
    clock = FakeClock(100.0)
    provider = StubMetricsProvider(
        info=make_hw_info(tier=HardwareProfileTier.HIGH, cores=8, nvml=True),
        metrics=make_metrics(cpu_pct=40.0, ram_avail_mb=700.0),
    )
    engine = ResourceManagementEngine(clock=clock, metrics_provider=provider)
    await engine.start()
    try:
        st_crit = await engine.get_status()
        assert st_crit.operational_state == ResourceOperationalState.CRITICAL
        st_manual = await engine.select_profile(
            ProfileSelectRequest(mode=ProfileSelectionMode.MANUAL, profile=OperationalProfileId.HIGH)
        )
        assert st_manual.effective_profile == OperationalProfileId.MINIMAL
        decisions = await engine.get_decisions(limit=10)
        assert any(d.outcome.value == "rejected" for d in decisions.decisions)
    finally:
        await engine.stop()


@pytest.mark.anyio
async def test_resource_stream_summary_contract_rejects_invalid_payload() -> None:
    from pydantic import ValidationError
    from app.schemas.resources import ResourceStreamSummary

    with pytest.raises(ValidationError):
        ResourceStreamSummary.model_validate({"contract_version": "0.7.1"})
    with pytest.raises(ValidationError):
        ResourceStreamSummary.model_validate(
            {
                "contract_version": "0.7.1",
                "operational_state": "ESTADO_INEXISTENTE",
                "selection_mode": "Automatic",
                "hardware_tier": "Balanced",
                "requested_profile": "Balanced",
                "effective_profile": "Balanced",
                "target_fps": 30,
                "processing_resolution": "720p",
                "allowed_workers": 2,
                "optional_workloads_paused": False,
                "cpu_moving_average_percent": 10.0,
                "cpu_pressure": "Normal",
                "ram_available_mb": 8000.0,
                "nexa_ram_budget_mb": 4000.0,
                "ram_pressure": "low",
                "vram_available": True,
                "nexa_vram_budget_mb": 4000.0,
                "vram_pressure": "Normal",
                "thermal_state": "Normal",
                "power_mode": "ac_full",
                "restriction_reasons": [],
                "recent_decisions": [],
            }
        )
