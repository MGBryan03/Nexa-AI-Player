import pytest
import app.main as main_module
from app.core.config import settings
from app.core.security import set_session_token_for_tests

settings.environment = "testing"

TEST_SESSION_TOKEN = "test-session-token-nexa-v040-secret"

@pytest.fixture(autouse=True)
def allow_testclient_and_inject_token(monkeypatch):
    monkeypatch.setattr(main_module, "ALLOWED_LOCAL_CLIENTS", {"127.0.0.1", "localhost", "testclient"})
    monkeypatch.setattr(main_module, "ALLOWED_HOST_HEADERS", {"127.0.0.1", "localhost", "testserver"})
    set_session_token_for_tests(TEST_SESSION_TOKEN)

@pytest.fixture
def auth_headers() -> dict[str, str]:
    return {"X-Nexa-Token": TEST_SESSION_TOKEN}
