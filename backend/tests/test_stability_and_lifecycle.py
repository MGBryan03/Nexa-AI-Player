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

    # Após saída do TestClient (lifespan finally), sampler encerrado e handlers de log fechados
    assert hardware_monitor.is_sampler_running is False
    logger = logging.getLogger("nexa.backend")
    assert len(logger.handlers) == 0

def test_structured_jsonl_logging_with_unicode(monkeypatch, tmp_path):
    monkeypatch.setattr(settings, "log_to_file", True)
    monkeypatch.setattr(settings, "logs_dir", tmp_path)
    configure_logging()
    log_event("INFO", "test", "unicode_check", "Inicialização concluída com acentuação: çãõéíóú!")
    shutdown_logging()

    log_file = Path(tmp_path) / "backend.jsonl"
    assert log_file.exists()
    lines = [json.loads(line) for line in log_file.read_text(encoding="utf-8").splitlines() if line.strip()]
    assert any("acentuação: çãõéíóú!" in entry["message"] for entry in lines)
