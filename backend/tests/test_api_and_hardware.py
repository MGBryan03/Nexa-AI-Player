import pytest
from fastapi.testclient import TestClient
from app.core.config import settings
from app.core.exceptions import MetricsCollectionError
from app.main import create_app
from app.schemas.system import ServiceStatus
from app.services.hardware_monitor import hardware_monitor
from app.services.service_registry import service_registry


@pytest.fixture(autouse=True)
def clean_runtime_state(monkeypatch):
    monkeypatch.setattr(settings, "log_to_file", False)
    monkeypatch.setattr(settings, "enable_hardware_monitoring", True)
    monkeypatch.setattr(settings, "max_cpu_percent_threshold", 99.9)
    monkeypatch.setattr(settings, "max_ram_percent_threshold", 99.9)
    hardware_monitor.reset_state_for_tests()
    service_registry.reset()
    yield
    hardware_monitor.reset_state_for_tests()
    service_registry.reset()


def test_lifespan_startup_and_shutdown():
    app = create_app()
    with TestClient(app) as client:
        res = client.get("/")
        assert res.status_code == 200
        assert res.json()["version"] == "0.3.1"
        assert service_registry.get("backend").status == ServiceStatus.RUNNING
        assert hardware_monitor.is_sampler_running is True

    assert service_registry.get("backend").status == ServiceStatus.STOPPED
    assert service_registry.get("hardware_monitoring").status == ServiceStatus.STOPPED
    assert hardware_monitor.is_sampler_running is False


def test_health_check_and_degraded_state():
    app = create_app()
    with TestClient(app) as client:
        res_ok = client.get("/api/v1/health")
        assert res_ok.status_code == 200
        assert res_ok.json()["status"] == "healthy"

        service_registry.set_status("hardware_monitoring", ServiceStatus.DEGRADED, "Teste degradado")
        res_deg = client.get("/api/v1/health")
        assert res_deg.status_code == 200
        assert res_deg.json()["status"] == "degraded"
        assert res_deg.json()["services_summary"]["DEGRADED"] == 1


def test_system_info_and_gpu_not_monitored():
    app = create_app()
    with TestClient(app) as client:
        res = client.get("/api/v1/system/info")
        assert res.status_code == 200
        data = res.json()
        assert data["processor"]["logical_cores"] >= 1
        assert "executable" not in data["python"]
        assert data["gpu"]["implemented"] is False
        assert data["gpu"]["monitored"] is False
        assert data["gpu"]["status"] == "NOT_IMPLEMENTED"


def test_system_metrics_cache_and_bounds():
    app = create_app()
    with TestClient(app) as client:
        res = client.get("/api/v1/system/metrics")
        assert res.status_code == 200
        data = res.json()
        assert data["cache"]["sample_sequence"] >= 1
        assert data["cache"]["is_stale"] is False
        assert 0.0 <= data["cpu"]["usage_percent"] <= 100.0
        assert data["ram"]["total_bytes"] > 0
        assert data["process"]["memory_rss_mb"] > 0


def test_services_registry_and_future_flags_ignored(monkeypatch):
    monkeypatch.setattr(settings, "enable_visual_capture", True)
    service_registry.reset()
    app = create_app()
    with TestClient(app) as client:
        res = client.get("/api/v1/services")
        assert res.status_code == 200
        data = res.json()
        assert data["total"] == 10
        by_name = {s["name"]: s for s in data["services"]}
        assert by_name["backend"]["status"] == "RUNNING"
        assert by_name["hardware_monitoring"]["status"] == "RUNNING"
        assert by_name["visual_capture"]["status"] == "NOT_IMPLEMENTED"
        assert by_name["visual_capture"]["enabled"] is False


def test_non_existent_route_404():
    app = create_app()
    with TestClient(app) as client:
        res = client.get("/api/v1/inexistente")
        assert res.status_code == 404
        assert res.json()["error"]["code"] == "NOT_FOUND"


def test_internal_exception_handling(monkeypatch):
    async def fail_metrics():
        raise MetricsCollectionError("Falha simulada")

    monkeypatch.setattr(hardware_monitor, "get_system_metrics", fail_metrics)
    app = create_app()
    with TestClient(app, raise_server_exceptions=False) as client:
        res = client.get("/api/v1/system/metrics")
        assert res.status_code == 503
        assert res.json()["error"]["code"] == "METRICS_COLLECTION_ERROR"
