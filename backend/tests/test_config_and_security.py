import pytest
from pydantic import ValidationError
from app.core.config import Settings, settings


def test_default_settings_restricted_to_localhost():
    assert settings.host in {"127.0.0.1", "localhost", "::1"}
    assert settings.port == 8765
    assert settings.workers == 1


def test_valid_custom_settings():
    custom = Settings(
        host="localhost",
        port=8766,
        log_level="DEBUG",
        log_to_file=False,
        max_cpu_percent_threshold=90.0,
    )
    assert custom.host == "localhost"
    assert custom.port == 8766
    assert custom.log_level == "DEBUG"


def test_invalid_external_host_rejected():
    with pytest.raises(ValidationError) as exc_info:
        Settings(host="0.0.0.0", log_to_file=False)
    assert "não permitido" in str(exc_info.value)


def test_invalid_port_rejected():
    with pytest.raises(ValidationError):
        Settings(port=80, log_to_file=False)
