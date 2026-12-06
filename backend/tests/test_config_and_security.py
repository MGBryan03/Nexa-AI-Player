import socket
import pytest
from fastapi.testclient import TestClient
from pydantic import ValidationError
from app.core.config import Settings, settings
from app.main import create_app
from run import is_ipv4_port_available


def test_default_settings_restricted_to_ipv4_localhost():
    assert settings.host in {"127.0.0.1", "localhost"}
    assert settings.port == 8765
    assert settings.workers == 1


def test_valid_custom_settings():
    custom = Settings(
        host="localhost",
        port=8766,
        log_level="DEBUG",
        log_to_file=False,
        monitoring_interval_seconds=1.5,
    )
    assert custom.host == "localhost"
    assert custom.port == 8766
    assert custom.monitoring_interval_seconds == 1.5


def test_invalid_external_and_ipv6_host_rejected():
    for forbidden_host in ("0.0.0.0", "::1", "192.168.1.10"):
        with pytest.raises(ValidationError):
            Settings(host=forbidden_host, log_to_file=False)


def test_invalid_port_rejected():
    with pytest.raises(ValidationError):
        Settings(port=80, log_to_file=False)


def test_port_occupied_detection():
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as occupied:
        occupied.bind(("127.0.0.1", 0))
        occupied.listen(1)
        bound_port = occupied.getsockname()[1]
        assert is_ipv4_port_available("127.0.0.1", bound_port) is False


def test_external_host_header_blocked_by_middleware():
    app = create_app()
    with TestClient(app) as client:
        res = client.get("/api/v1/health", headers={"host": "https://example.com"})
        assert res.status_code == 403
        assert res.json()["error"]["code"] == "LOCAL_ACCESS_ONLY"


def test_setup_script_rejects_incompatible_python_version(monkeypatch):
    from scripts import setup_env

    monkeypatch.setattr(setup_env.sys, "version_info", (3, 12, 0, "final", 0))
    monkeypatch.setattr(setup_env.shutil, "which", lambda _: None)
    with pytest.raises(RuntimeError, match="Python 3.11"):
        setup_env.find_python_311()

