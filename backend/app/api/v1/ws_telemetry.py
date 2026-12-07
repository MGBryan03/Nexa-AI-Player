import asyncio
from collections import deque
import contextlib
from datetime import datetime, timezone
import json
import os
import time
from fastapi import APIRouter, WebSocket, WebSocketDisconnect, status
from app.core.config import settings
from app.core.logger import log_event
from app.core.security import extract_ws_token, is_local_websocket_allowed, is_valid_token
from app.services.hardware_monitor import hardware_monitor
from app.services.resources import resource_manager
from app.services.service_registry import service_registry

ws_router = APIRouter(tags=["Telemetria WebSocket"])

MAX_ACTIVE_WS_CLIENTS = 4
SEND_TIMEOUT_SECONDS = 1.5
MAX_WS_INCOMING_BYTES = 1024
WS_RATE_WINDOW_SECONDS = 5.0
WS_MAX_MESSAGES_PER_WINDOW = 20
WS_PROCESS_TIMEOUT_SECONDS = 1.0

_active_clients = 0
_clients_lock = asyncio.Lock()

@ws_router.websocket("/ws/telemetry")
async def telemetry_stream(websocket: WebSocket) -> None:
    global _active_clients

    if not is_local_websocket_allowed(websocket):
        log_event("WARNING", "security", "ws_external_blocked", "Conexão WebSocket fora do localhost bloqueada.")
        await websocket.close(code=status.WS_1008_POLICY_VIOLATION, reason="Local access only")
        return

    token = extract_ws_token(websocket)
    if not is_valid_token(token):
        log_event("WARNING", "security", "ws_unauthorized", "Conexão WebSocket rejeitada por token inválido ou ausente.")
        await websocket.close(code=status.WS_1008_POLICY_VIOLATION, reason="Unauthorized")
        return

    async with _clients_lock:
        if _active_clients >= MAX_ACTIVE_WS_CLIENTS:
            log_event("WARNING", "ws_telemetry", "ws_max_clients", "Limite máximo de clientes WebSocket atingido.")
            await websocket.close(code=status.WS_1013_TRY_AGAIN_LATER, reason="Too many connections")
            return
        _active_clients += 1

    await websocket.accept()
    log_event("INFO", "ws_telemetry", "ws_connected", "Cliente autenticado conectado ao stream de telemetria.")

    stop_event = asyncio.Event()
    msg_timestamps: deque[float] = deque()

    async def handle_client_message(raw_msg: str) -> None:
        if len(raw_msg.encode("utf-8")) > MAX_WS_INCOMING_BYTES:
            log_event("WARNING", "security", "ws_payload_too_large", "Mensagem WebSocket excedeu o limite máximo permitido.")
            await websocket.close(code=status.WS_1009_MESSAGE_TOO_BIG, reason="Message too large")
            stop_event.set()
            return

        now = time.monotonic()
        while msg_timestamps and (now - msg_timestamps[0]) > WS_RATE_WINDOW_SECONDS:
            msg_timestamps.popleft()
        if len(msg_timestamps) >= WS_MAX_MESSAGES_PER_WINDOW:
            log_event("WARNING", "security", "ws_rate_limited", "Cliente WebSocket desconectado por excesso de mensagens.")
            await websocket.close(code=status.WS_1008_POLICY_VIOLATION, reason="Rate limit exceeded")
            stop_event.set()
            return
        msg_timestamps.append(now)

        stripped = raw_msg.strip()
        is_ping = stripped.lower() == "ping"
        ping_id = None
        if not is_ping and stripped.startswith("{"):
            try:
                parsed_msg = json.loads(stripped)
                if isinstance(parsed_msg, dict) and parsed_msg.get("type") == "ping":
                    is_ping = True
                    ping_id = parsed_msg.get("id")
            except json.JSONDecodeError:
                pass
        if is_ping:
            await asyncio.wait_for(
                websocket.send_json(
                    {
                        "type": "pong",
                        "id": ping_id,
                        "timestamp": datetime.now(timezone.utc).isoformat(),
                        "instance_id": hardware_monitor.instance_id,
                        "protocol_version": settings.protocol_version,
                    }
                ),
                timeout=SEND_TIMEOUT_SECONDS,
            )

    async def receiver_loop() -> None:
        try:
            while not stop_event.is_set():
                raw_msg = await websocket.receive_text()
                await asyncio.wait_for(handle_client_message(raw_msg), timeout=WS_PROCESS_TIMEOUT_SECONDS)
        except (WebSocketDisconnect, asyncio.CancelledError, Exception):
            stop_event.set()

    recv_task = asyncio.create_task(receiver_loop())

    try:
        while not stop_event.is_set():
            metrics = await hardware_monitor.get_system_metrics()
            adv_metrics = await hardware_monitor.get_hardware_metrics()
            services = service_registry.get_summary()
            resources_summary = await resource_manager.get_stream_summary()

            envelope = {
                "type": "telemetry",
                "timestamp": datetime.now(timezone.utc).isoformat(),
                "sequence": metrics.cache.sample_sequence,
                "instance_id": hardware_monitor.instance_id,
                "pid": os.getpid(),
                "protocol_version": settings.protocol_version,
                "metrics": metrics.model_dump(mode="json"),
                "hardware": adv_metrics.model_dump(mode="json"),
                "services": services.model_dump(mode="json"),
                "resources": resources_summary.model_dump(mode="json"),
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
        async with _clients_lock:
            _active_clients = max(0, _active_clients - 1)
        with contextlib.suppress(Exception):
            await websocket.close()
        log_event("INFO", "ws_telemetry", "ws_disconnected", "Cliente desconectado do stream de telemetria.")
