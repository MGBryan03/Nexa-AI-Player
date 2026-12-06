import os
import secrets
from urllib.parse import urlparse
from fastapi import Header, HTTPException, WebSocket, status
from app.core.config import settings

_RUNTIME_SESSION_TOKEN: str = os.environ.get("NEXA_SESSION_TOKEN", "").strip() or secrets.token_hex(32)
ALLOWED_LOCAL_CLIENTS = {"127.0.0.1", "localhost"}
ALLOWED_HOST_HEADERS = {"127.0.0.1", "localhost"}

def get_session_token() -> str:
    return _RUNTIME_SESSION_TOKEN

def set_session_token_for_tests(token: str) -> None:
    global _RUNTIME_SESSION_TOKEN
    _RUNTIME_SESSION_TOKEN = token

def is_valid_token(candidate: str | None) -> bool:
    if not candidate or not _RUNTIME_SESSION_TOKEN:
        return False
    return secrets.compare_digest(candidate.strip(), _RUNTIME_SESSION_TOKEN)

async def require_session_token(x_nexa_token: str | None = Header(default=None, alias="X-Nexa-Token")) -> None:
    if not is_valid_token(x_nexa_token):
        raise HTTPException(
            status_code=status.HTTP_401_UNAUTHORIZED,
            detail="Token de sessão ausente ou inválido.",
        )

def extract_ws_token(websocket: WebSocket) -> str | None:
    return websocket.headers.get("x-nexa-token")

def is_local_websocket_allowed(websocket: WebSocket) -> bool:
    allowed_clients = set(ALLOWED_LOCAL_CLIENTS)
    allowed_hosts = set(ALLOWED_HOST_HEADERS)
    if settings.environment == "testing":
        allowed_clients.add("testclient")
        allowed_hosts.add("testserver")

    client_host = websocket.client.host if websocket.client else ""
    if client_host not in allowed_clients:
        return False
    raw_host = websocket.headers.get("host", "").split(":")[0].lower()
    if raw_host and raw_host not in allowed_hosts:
        return False
    origin = websocket.headers.get("origin", "").strip()
    if origin:
        parsed = urlparse(origin)
        origin_host = (parsed.hostname or "").lower()
        if origin_host not in allowed_hosts and origin not in {"tauri://localhost", "http://tauri.localhost", "https://tauri.localhost"}:
            return False
    return True
