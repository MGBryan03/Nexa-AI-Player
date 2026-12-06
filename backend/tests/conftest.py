import pytest
import app.main as main_module

@pytest.fixture(autouse=True)
def allow_testclient_in_tests_only(monkeypatch):
    monkeypatch.setattr(main_module, "ALLOWED_LOCAL_CLIENTS", {"127.0.0.1", "localhost", "testclient"})
    monkeypatch.setattr(main_module, "ALLOWED_HOST_HEADERS", {"127.0.0.1", "localhost", "testserver"})
