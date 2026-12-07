import threading
import pytest
from fastapi.testclient import TestClient
from app.core.config import settings
from app.main import create_app
from app.schemas.system import ServiceStatus
from app.services.hardware_monitor import hardware_monitor
from app.services.service_registry import service_registry

@pytest.fixture(autouse=True)
def reset_runtime(monkeypatch):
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

def test_root_identity_and_health_contract(auth_headers):
    app = create_app()
    with TestClient(app) as client:
        root = client.get("/")
        assert root.status_code == 200
        r_data = root.json()
        assert r_data["name"] == settings.app_name
        assert r_data["version"] == "0.5.3"

        health = client.get("/api/v1/health", headers=auth_headers)
        assert health.status_code == 200
        h_data = health.json()
        assert h_data["status"] == "healthy"
        assert h_data["version"] == "0.5.3"
        assert h_data["protocol_version"] == "0.5.3"
        assert len(h_data["instance_id"]) >= 32
        assert h_data["pid"] >= 1

def test_system_info_and_metrics_contracts(auth_headers):
    app = create_app()
    with TestClient(app) as client:
        info_res = client.get("/api/v1/system/info", headers=auth_headers)
        assert info_res.status_code == 200
        info = info_res.json()
        assert info["processor"]["logical_cores"] >= 1
        assert info["gpu"]["implemented"] is True
        assert info["gpu"]["status"] in (ServiceStatus.AVAILABLE.value, ServiceStatus.DEGRADED.value)

        metrics_res = client.get("/api/v1/system/metrics", headers=auth_headers)
        assert metrics_res.status_code == 200
        m = metrics_res.json()
        assert 0.0 <= m["cpu"]["usage_percent"] <= 100.0
        assert len(m["cpu"]["per_core_percent"]) == info["processor"]["logical_cores"]
        assert m["ram"]["total_mb"] > 0
        assert m["cache"]["sample_sequence"] >= 1
        assert m["cache"]["is_stale"] is False

def test_services_registry_and_cpu_dedicated_thread(auth_headers):
    main_tid = threading.get_ident()
    app = create_app()
    with TestClient(app) as client:
        svc_res = client.get("/api/v1/services", headers=auth_headers)
        assert svc_res.status_code == 200
        svc_data = svc_res.json()
        assert svc_data["total"] == 10

        worker_tid = hardware_monitor.worker_thread_id
        assert worker_tid is not None
        assert worker_tid != main_tid

        client.get("/api/v1/system/metrics", headers=auth_headers)
        assert hardware_monitor.worker_thread_id == worker_tid

