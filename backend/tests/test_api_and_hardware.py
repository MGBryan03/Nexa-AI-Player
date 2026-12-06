from fastapi.testclient import TestClient
from app.core.exceptions import MetricsCollectionError
from app.main import create_app
from app.schemas.system import ServiceStatus
from app.services.hardware_monitor import hardware_monitor
from app.services.service_registry import service_registry


def test_lifespan_startup_and_shutdown():
    service_registry.reset()
    app = create_app()

    with TestClient(app) as client:
        res = client.get("/")
        assert res.status_code == 200
        body = res.json()
        assert body["version"] == "0.3.0"
        assert body["status"] == "online"
        assert service_registry.get("backend").status == ServiceStatus.RUNNING

    # Após sair do context manager (shutdown), recursos devem estar encerrados
    assert service_registry.get("backend").status == ServiceStatus.STOPPED
    assert service_registry.get("hardware_monitoring").status == ServiceStatus.STOPPED


def test_health_check_endpoint():
    app = create_app()
    with TestClient(app) as client:
        res = client.get("/api/v1/health")
        assert res.status_code == 200
        data = res.json()
        assert data["status"] == "healthy"
        assert data["version"] == "0.3.0"
        assert data["uptime_seconds"] >= 0
        assert "RUNNING" in data["services_summary"]


def test_system_info_real_data_and_gpu_not_implemented():
    app = create_app()
    with TestClient(app) as client:
        res = client.get("/api/v1/system/info")
        assert res.status_code == 200
        data = res.json()

        assert len(data["os"]["system"]) > 0
        assert data["processor"]["logical_cores"] >= 1
        assert data["python"]["version"].startswith("3.")

        # GPU deve estar explicitamente marcada como não implementada nesta fase
        assert data["gpu"]["implemented"] is False
        assert data["gpu"]["status"] == "NOT_IMPLEMENTED"
        assert data["gpu"]["target_phase"] == "Fase 05"


def test_system_metrics_cpu_and_ram_bounds():
    app = create_app()
    with TestClient(app) as client:
        res = client.get("/api/v1/system/metrics")
        assert res.status_code == 200
        data = res.json()

        cpu = data["cpu"]
        assert 0.0 <= cpu["usage_percent"] <= 100.0
        assert len(cpu["per_core_percent"]) >= 1

        ram = data["ram"]
        assert ram["total_bytes"] > 0
        assert ram["used_bytes"] > 0
        assert ram["available_bytes"] > 0
        assert 0.0 <= ram["usage_percent"] <= 100.0

        proc = data["process"]
        assert proc["pid"] > 0
        assert proc["memory_rss_mb"] > 0
        assert proc["threads_count"] >= 1


def test_services_registry_states():
    app = create_app()
    with TestClient(app) as client:
        res = client.get("/api/v1/services")
        assert res.status_code == 200
        data = res.json()

        assert data["total"] == 10
        services_map = {s["name"]: s["status"] for s in data["services"]}

        assert services_map["backend"] == "RUNNING"
        assert services_map["hardware_monitoring"] == "RUNNING"
        assert services_map["visual_capture"] == "NOT_IMPLEMENTED"
        assert services_map["computer_vision"] == "NOT_IMPLEMENTED"
        assert services_map["simulation"] == "NOT_IMPLEMENTED"
        assert services_map["training"] == "NOT_IMPLEMENTED"
        assert services_map["agents"] == "NOT_IMPLEMENTED"
        assert services_map["models_manager"] == "NOT_IMPLEMENTED"
        assert services_map["database"] == "NOT_IMPLEMENTED"
        assert services_map["telemetry"] == "NOT_IMPLEMENTED"


def test_non_existent_route_returns_standardized_404():
    app = create_app()
    with TestClient(app) as client:
        res = client.get("/api/v1/rota-inexistente")
        assert res.status_code == 404
        body = res.json()
        assert body["status"] == "error"
        assert body["error"]["code"] == "NOT_FOUND"


def test_internal_exception_handling(monkeypatch):
    def fake_failure():
        raise MetricsCollectionError("Erro simulado de sensor")

    monkeypatch.setattr(hardware_monitor, "get_system_metrics", fake_failure)
    app = create_app()
    with TestClient(app) as client:
        res = client.get("/api/v1/system/metrics")
        assert res.status_code == 500
        body = res.json()
        assert body["status"] == "error"
        assert body["error"]["code"] == "METRICS_COLLECTION_ERROR"
        assert "traceback" not in str(body).lower()
