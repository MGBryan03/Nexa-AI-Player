import asyncio
import contextlib
from datetime import datetime, timezone
from fastapi import APIRouter, WebSocket, WebSocketDisconnect, status
from app.core.config import settings
from app.core.logger import log_event
from app.core.security import extract_ws_token, is_valid_token
from app.services.hardware_monitor import hardware_monitor
from app.services.service_registry import service_registry

ws_router = APIRouter(tags=["Telemetria WebSocket"])

MAX_ACTIVE_WS_CLIENTS = 4
SEND_TIMEOUT_SECONDS = 1.5
_active_clients = 0

@ws_router.websocket("/ws/telemetry")
async def telemetry_stream(websocket: WebSocket) -> None:
    global _active_clients

    token = extract_ws_token(websocket)
    if not is_valid_token(token):
        log_event("WARNING", "security", "ws_unauthorized", "Conexão WebSocket rejeitada por token inválido ou ausente.")
        await websocket.close(code=status.WS_1008_POLICY_VIOLATION, reason="Unauthorized")
        return

    if _active_clients >= MAX_ACTIVE_WS_CLIENTS:
        log_event("WARNING", "ws_telemetry", "ws_max_clients", "Limite máximo de clientes WebSocket atingido.")
        await websocket.close(code=status.WS_1013_TRY_AGAIN_LATER, reason="Too many connections")
        return

    await websocket.accept()
    _active_clients += 1
    log_event("INFO", "ws_telemetry", "ws_connected", "Cliente autenticado conectado ao stream de telemetria.")

    stop_event = asyncio.Event()

    async def receiver_loop() -> None:
        try:
            while not stop_event.is_set():
                raw_msg = await websocket.receive_text()
                if raw_msg.strip().lower() == "ping":
                    await asyncio.wait_for(
                        websocket.send_json(
                            {
                                "type": "pong",
                                "timestamp": datetime.now(timezone.utc).isoformat(),
                            }
                        ),
                        timeout=SEND_TIMEOUT_SECONDS,
                    )
        except (WebSocketDisconnect, asyncio.CancelledError, Exception):
            stop_event.set()

    recv_task = asyncio.create_task(receiver_loop())

    try:
        while not stop_event.is_set():
            metrics = await hardware_monitor.get_system_metrics()
            services = service_registry.get_summary()

            envelope = {
                "type": "telemetry",
                "timestamp": datetime.now(timezone.utc).isoformat(),
                "sequence": metrics.cache.sample_sequence,
                "metrics": metrics.model_dump(mode="json"),
                "services": services.model_dump(mode="json"),
            }
            await asyncio.wait_for(websocket.send_json(envelope), timeout=SEND_TIMEOUT_SECONDS)

            try:
                await asyncio.wait_for(stop_event.wait(), timeout=settings.telemetry_ws_interval_seconds)
            except asyncio.TimeoutError:
                pass
    except (WebSocketDisconnect, asyncio.CancelledError):
        pass
    except Exception as exc:
        log_event("WARNING", "ws_telemetry", "ws_stream_closed", f"Stream WebSocket encerrado: {type(exc).__name__}")
    finally:
        stop_event.set()
        recv_task.cancel()
        with contextlib.suppress(asyncio.CancelledError):
            await recv_task
        _active_clients = max(0, _active_clients - 1)
        with contextlib.suppress(Exception):
            await websocket.close()
        log_event("INFO", "ws_telemetry", "ws_disconnected", "Cliente desconectado do stream de telemetria.")
