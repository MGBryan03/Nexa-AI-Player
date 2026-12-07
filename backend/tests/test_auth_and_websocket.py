import pytest
from fastapi.testclient import TestClient
from starlette.websockets import WebSocketDisconnect
from app.core.config import settings
from app.main import create_app
from app.services.hardware_monitor import hardware_monitor
from app.services.service_registry import service_registry
from tests.conftest import TEST_SESSION_TOKEN

@pytest.fixture(autouse=True)
def clean_state(monkeypatch):
    monkeypatch.setattr(settings, "log_to_file", False)
    monkeypatch.setattr(settings, "enable_hardware_monitoring", True)
    monkeypatch.setattr(settings, "max_cpu_percent_threshold", 99.9)
    monkeypatch.setattr(settings, "max_ram_percent_threshold", 99.9)
    monkeypatch.setattr(settings, "telemetry_ws_interval_seconds", 0.5)
    hardware_monitor.reset_state_for_tests()
    service_registry.reset()
    yield
    hardware_monitor.reset_state_for_tests()
    service_registry.reset()

def test_http_endpoints_reject_missing_or_invalid_token():
    app = create_app()
    with TestClient(app) as client:
        root = client.get("/")
        assert root.status_code == 200
        assert root.json()["version"] == "0.5.2"

        res_missing = client.get("/api/v1/health")
        assert res_missing.status_code == 401
        assert res_missing.json()["error"]["code"] == "UNAUTHORIZED"

        res_wrong = client.get("/api/v1/system/metrics", headers={"X-Nexa-Token": "token-invalido"})
        assert res_wrong.status_code == 401

def test_websocket_rejects_unauthenticated_and_query_string_token():
    app = create_app()
    with TestClient(app) as client:
        with pytest.raises(WebSocketDisconnect) as exc_missing:
            with client.websocket_connect("/api/v1/ws/telemetry"):
                pass
        assert exc_missing.value.code == 1008

        # Fase 04.1 (Item 7.1): token pela URL deve ser estritamente rejeitado
        with pytest.raises(WebSocketDisconnect) as exc_query:
            with client.websocket_connect(f"/api/v1/ws/telemetry?token={TEST_SESSION_TOKEN}"):
                pass
        assert exc_query.value.code == 1008

        with pytest.raises(WebSocketDisconnect) as exc_wrong:
            with client.websocket_connect("/api/v1/ws/telemetry", headers={"X-Nexa-Token": "errado"}):
                pass
        assert exc_wrong.value.code == 1008

def test_websocket_rejects_external_origin_and_oversized_payload():
    app = create_app()
    with TestClient(app) as client:
        with pytest.raises(WebSocketDisconnect) as exc_origin:
            with client.websocket_connect(
                "/api/v1/ws/telemetry",
                headers={"X-Nexa-Token": TEST_SESSION_TOKEN, "Origin": "https://example.com"},
            ):
                pass
        assert exc_origin.value.code == 1008

        with client.websocket_connect(
            "/api/v1/ws/telemetry",
            headers={"X-Nexa-Token": TEST_SESSION_TOKEN},
        ) as ws:
            _ = ws.receive_json()
            ws.send_text("x" * 2048)
            with pytest.raises(WebSocketDisconnect) as exc_big:
                ws.receive_json()
            assert exc_big.value.code == 1009

def test_websocket_authenticated_telemetry_and_ping_pong():
    app = create_app()
    with TestClient(app) as client:
        with client.websocket_connect(
            "/api/v1/ws/telemetry",
            headers={"X-Nexa-Token": TEST_SESSION_TOKEN},
        ) as ws:
            msg = ws.receive_json()
            assert msg["type"] == "telemetry"
            assert msg["sequence"] >= 1
            assert msg["protocol_version"] == "0.5.2"
            assert len(msg["instance_id"]) >= 32
            assert msg["pid"] >= 1
            assert "cpu" in msg["metrics"]
            assert "ram" in msg["metrics"]
            assert msg["services"]["total"] == 10

            ws.send_text("ping")
            pong = ws.receive_json()
            assert pong["type"] == "pong"
            assert pong["instance_id"] == msg["instance_id"]

