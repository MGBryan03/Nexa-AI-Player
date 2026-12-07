import json
import logging
import time
from pathlib import Path
import pytest
from fastapi.testclient import TestClient
from app.api.v1.routes import register_uvicorn_server, set_shutdown_hook_for_tests
from app.core.config import settings
from app.core.logger import configure_logging, log_event, shutdown_logging
from app.main import create_app
from app.services.hardware_monitor import hardware_monitor
from app.services.service_registry import service_registry

@pytest.fixture(autouse=True)
def reset_all(monkeypatch):
    monkeypatch.setattr(settings, "log_to_file", False)
    monkeypatch.setattr(settings, "enable_hardware_monitoring", True)
    monkeypatch.setattr(settings, "max_cpu_percent_threshold", 99.9)
    monkeypatch.setattr(settings, "max_ram_percent_threshold", 99.9)
    monkeypatch.setattr(settings, "monitoring_interval_seconds", 0.3)
    set_shutdown_hook_for_tests(None)
    hardware_monitor.reset_state_for_tests()
    service_registry.reset()
    yield
    set_shutdown_hook_for_tests(None)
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

def test_graceful_shutdown_endpoint_triggers_asgi_exit_and_lifespan(monkeypatch, tmp_path, auth_headers):
    monkeypatch.setattr(settings, "log_to_file", True)
    monkeypatch.setattr(settings, "logs_dir", tmp_path)

    class DummyUvicornServer:
        def __init__(self) -> None:
            self.should_exit = False

    dummy_server = DummyUvicornServer()
    register_uvicorn_server(dummy_server)

    app = create_app()
    with TestClient(app) as client:
        assert hardware_monitor.is_sampler_running is True
        res = client.post("/api/v1/system/shutdown", headers=auth_headers)
        assert res.status_code == 200
        body = res.json()
        assert body["status"] == "shutting_down"
        assert body["instance_id"] == hardware_monitor.instance_id

        time.sleep(0.2)
        assert dummy_server.should_exit is True

    # ApÃ³s saÃ­da do TestClient (lifespan finally), sampler encerrado e handlers de log fechados
    assert hardware_monitor.is_sampler_running is False
    logger = logging.getLogger("nexa.backend")
    assert len(logger.handlers) == 0

def test_structured_jsonl_logging_with_unicode(monkeypatch, tmp_path):
    monkeypatch.setattr(settings, "log_to_file", True)
    monkeypatch.setattr(settings, "logs_dir", tmp_path)
    configure_logging()
    log_event("INFO", "test", "unicode_check", "InicializaÃ§Ã£o concluÃ­da com acentuaÃ§Ã£o: Ã§Ã£ÃµÃ©Ã­Ã³Ãº!")
    shutdown_logging()

    log_file = Path(tmp_path) / "backend.jsonl"
    assert log_file.exists()
    lines = [json.loads(line) for line in log_file.read_text(encoding="utf-8").splitlines() if line.strip()]
    assert any("acentuaÃ§Ã£o: Ã§Ã£ÃµÃ©Ã­Ã³Ãº!" in entry["message"] for entry in lines)


def test_log_rotation_creates_backup_files(monkeypatch, tmp_path):
    monkeypatch.setattr(settings, "log_to_file", True)
    monkeypatch.setattr(settings, "logs_dir", tmp_path)
    monkeypatch.setattr(settings, "log_max_bytes", 1024)
    monkeypatch.setattr(settings, "log_backup_count", 2)

    shutdown_logging()
    configure_logging()
    for idx in range(70):
        log_event("INFO", "rotation_test", "entry", f"Log estruturado #{idx} - preenchimento para rotaÃ§Ã£o")
    shutdown_logging()

    files = list(Path(tmp_path).glob("backend.jsonl*"))
    assert len(files) >= 2


def test_stale_sample_detection_when_timestamp_is_old(auth_headers):
    app = create_app()
    with TestClient(app) as client:
        assert hardware_monitor._cached_sample is not None
        hardware_monitor._cached_sample.collected_monotonic -= settings.stale_threshold_seconds + 2.0
        res = client.get("/api/v1/system/metrics", headers=auth_headers)
        assert res.status_code == 200
        body = res.json()
        assert body["cache"]["is_stale"] is True
        assert body["cache"]["sample_age_seconds"] > settings.stale_threshold_seconds


def test_monitor_recovers_after_transient_collection_failure(monkeypatch, auth_headers):
    original_read = hardware_monitor._read_raw_sample
    state = {"fail": True}

    def flaky_read(sequence: int):
        if sequence == 2 and state["fail"]:
            state["fail"] = False
            raise RuntimeError("Falha transitÃ³ria simulada")
        return original_read(sequence)

    monkeypatch.setattr(hardware_monitor, "_read_raw_sample", flaky_read)
    app = create_app()
    with TestClient(app) as client:
        time.sleep(0.75)
        res = client.get("/api/v1/system/metrics", headers=auth_headers)
        assert res.status_code == 200
        assert hardware_monitor._consecutive_failures == 0
        assert res.json()["backend"]["status"] in ("RUNNING", "AVAILABLE")


def test_heartbeat_endpoint_and_ws_json_ping_pong(auth_headers):
    app = create_app()
    with TestClient(app) as client:
        hb = client.get("/api/v1/heartbeat", headers=auth_headers)
        assert hb.status_code == 200
        hb_data = hb.json()
        assert hb_data["status"] == "alive"
        assert hb_data["protocol_version"] == "0.5.3"
        assert hb_data["instance_id"] == hardware_monitor.instance_id

        with client.websocket_connect("/api/v1/ws/telemetry", headers=auth_headers) as ws:
            first = ws.receive_json()
            assert first["type"] == "telemetry"
            ws.send_text('{"type":"ping","id":"hb-42"}')
            pong = ws.receive_json()
            while pong.get("type") == "telemetry":
                pong = ws.receive_json()
            assert pong["type"] == "pong"
            assert pong["id"] == "hb-42"
            assert pong["instance_id"] == hardware_monitor.instance_id

