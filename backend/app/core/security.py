import os
import secrets
from fastapi import Header, HTTPException, WebSocket, status

_RUNTIME_SESSION_TOKEN: str = os.environ.get("NEXA_SESSION_TOKEN", "").strip() or secrets.token_hex(32)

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
    header_token = websocket.headers.get("x-nexa-token")
    if header_token:
        return header_token
    return websocket.query_params.get("token")
