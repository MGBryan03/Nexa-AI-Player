import asyncio
import json
import time
from pathlib import Path
import pytest
from fastapi.testclient import TestClient
from app.core.config import settings
from app.core.logger import configure_logging, log_event, shutdown_logging
from app.main import create_app
from app.schemas.system import ServiceStatus
from app.services.hardware_monitor import hardware_monitor
from app.services.service_registry import service_registry


@pytest.fixture(autouse=True)
def reset_all(monkeypatch):
    monkeypatch.setattr(settings, "log_to_file", False)
    monkeypatch.setattr(settings, "enable_hardware_monitoring", True)
    monkeypatch.setattr(settings, "max_cpu_percent_threshold", 99.9)
    monkeypatch.setattr(settings, "max_ram_percent_threshold", 99.9)
    monkeypatch.setattr(settings, "monitoring_interval_seconds", 0.3)
    hardware_monitor.reset_state_for_tests()
    service_registry.reset()
    yield
    hardware_monitor.reset_state_for_tests()
    service_registry.reset()
    shutdown_logging()


def test_monitoring_disabled_returns_503(monkeypatch, auth_headers):
    monkeypatch.setattr(settings, "enable_hardware_monitoring", False)
    service_registry.reset()
    app = create_app()
    with TestClient(app) as client:
        res = client.get("/api/v1/system/metrics", headers=auth_headers)
        assert res.status_code == 503
        assert res.json()["error"]["code"] == "SERVICE_UNAVAILABLE"


def test_collection_failure_and_recovery(monkeypatch, auth_headers):
    async def run_flow():
        await hardware_monitor.start()
        assert service_registry.get("hardware_monitoring").status == ServiceStatus.RUNNING

        original_reader = hardware_monitor._read_raw_sample

        def broken_reader(seq: int):
            raise RuntimeError("Sensor offline")

        monkeypatch.setattr(hardware_monitor, "_read_raw_sample", broken_reader)
        await hardware_monitor.collect_sample_once(force=True)
        assert service_registry.get("hardware_monitoring").status == ServiceStatus.DEGRADED

        monkeypatch.setattr(hardware_monitor, "_read_raw_sample", original_reader)
        await hardware_monitor.collect_sample_once(force=True)
        assert service_registry.get("hardware_monitoring").status == ServiceStatus.RUNNING
        await hardware_monitor.stop()

    asyncio.run(run_flow())


def test_concurrent_requests_no_duplicate_collection(auth_headers):
    async def run_concurrent():
        await hardware_monitor.start()
        seq_before = hardware_monitor._cached_sample.sequence
        results = await asyncio.gather(*[hardware_monitor.get_system_metrics() for _ in range(15)])
        sequences = {item.cache.sample_sequence for item in results}
        assert len(sequences) == 1
        assert seq_before in sequences
        await hardware_monitor.stop()

    asyncio.run(run_concurrent())


def test_monitoring_interval_respected(auth_headers):
    async def run_interval():
        await hardware_monitor.start()
        seq_1 = hardware_monitor._cached_sample.sequence
        await asyncio.sleep(0.1)
        await hardware_monitor.collect_sample_once(force=False)
        assert hardware_monitor._cached_sample.sequence == seq_1

        await asyncio.sleep(0.35)
        assert hardware_monitor._cached_sample.sequence > seq_1
        await hardware_monitor.stop()

    asyncio.run(run_interval())


def test_stale_sample_explicitly_identified(monkeypatch, auth_headers):
    monkeypatch.setattr(settings, "stale_sample_multiplier", 1.5)

    async def run_stale():
        await hardware_monitor.start()
        hardware_monitor._cached_sample.collected_monotonic = time.monotonic() - 2.0
        metrics = await hardware_monitor.get_system_metrics()
        assert metrics.cache.is_stale is True
        assert metrics.backend.within_limits is False
        assert service_registry.get("hardware_monitoring").status == ServiceStatus.DEGRADED
        await hardware_monitor.stop()

    asyncio.run(run_stale())


def test_repeated_start_does_not_duplicate_sampler(auth_headers):
    async def run_double_start():
        await hardware_monitor.start()
        first_task = hardware_monitor._sampler_task
        await hardware_monitor.start()
        assert hardware_monitor._sampler_task is first_task
        await hardware_monitor.stop()

    asyncio.run(run_double_start())


def test_shutdown_releases_resources_on_exception(auth_headers):
    app = create_app()
    with pytest.raises(RuntimeError):
        with TestClient(app):
            assert hardware_monitor.is_sampler_running is True
            raise RuntimeError("Erro simulado durante operação")

    assert hardware_monitor.is_sampler_running is False
    assert service_registry.get("hardware_monitoring").status == ServiceStatus.STOPPED


def test_structured_json_logs_and_rotation(tmp_path: Path, auth_headers):
    configure_logging(
        log_level="INFO",
        log_to_file=True,
        logs_dir=tmp_path,
        max_bytes=1200,
        backup_count=2,
    )
    for i in range(40):
        log_event("INFO", "test_mod", "bulk_event", f"Mensagem de teste número {i}", data={"token": "secret123"})

    shutdown_logging()

    main_log = tmp_path / "backend.jsonl"
    assert main_log.exists()
    rotated_log = tmp_path / "backend.jsonl.1"
    assert rotated_log.exists()

    lines = main_log.read_text(encoding="utf-8").strip().splitlines()
    parsed = json.loads(lines[-1])
    assert parsed["level"] == "INFO"
    assert parsed["data"]["token"] == "[REDACTED]"


def test_frozen_dependencies_lockfile_valid(auth_headers):
    lock_path = Path(__file__).resolve().parents[1] / "requirements-lock.txt"
    assert lock_path.exists()
    content = lock_path.read_text(encoding="utf-8")
    for pkg in ("fastapi==", "uvicorn==", "pydantic==", "pydantic-settings==", "psutil=="):
        assert pkg in content
