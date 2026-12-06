import json
import logging
import sys
from datetime import datetime, timezone
from logging.handlers import RotatingFileHandler
from pathlib import Path
from typing import Any
from app.core.config import settings

SENSITIVE_KEYS = {"password", "secret", "token", "api_key", "authorization", "executable", "path_abs"}

def _sanitize_data(data: dict[str, Any]) -> dict[str, Any]:
    sanitized: dict[str, Any] = {}
    for key, value in data.items():
        if key.lower() in SENSITIVE_KEYS:
            sanitized[key] = "[REDACTED]"
        elif isinstance(value, dict):
            sanitized[key] = _sanitize_data(value)
        else:
            sanitized[key] = value
    return sanitized

class JsonFormatter(logging.Formatter):
    def format(self, record: logging.LogRecord) -> str:
        log_payload: dict[str, Any] = {
            "timestamp": datetime.now(timezone.utc).isoformat(),
            "level": record.levelname,
            "module": record.name,
            "event": getattr(record, "event", "general"),
            "message": record.getMessage(),
        }

        extra_data = getattr(record, "data", None)
        if isinstance(extra_data, dict):
            log_payload["data"] = _sanitize_data(extra_data)

        if record.exc_info:
            log_payload["exception"] = self.formatException(record.exc_info)

        return json.dumps(log_payload, ensure_ascii=False)

def configure_logging(
    log_level: str | None = None,
    log_to_file: bool | None = None,
    logs_dir: Path | None = None,
    max_bytes: int | None = None,
    backup_count: int | None = None,
) -> logging.Logger:
    shutdown_logging()

    level_name = log_level or settings.log_level
    use_file = settings.log_to_file if log_to_file is None else log_to_file
    target_dir = logs_dir or settings.logs_dir
    limit_bytes = max_bytes or settings.log_max_bytes
    backups = backup_count or settings.log_backup_count

    logger = logging.getLogger("nexa_backend")
    logger.setLevel(getattr(logging, level_name))
    logger.propagate = False

    formatter = JsonFormatter()

    console_handler = logging.StreamHandler(sys.stdout)
    console_handler.setFormatter(formatter)
    logger.addHandler(console_handler)

    if use_file:
        target_dir.mkdir(parents=True, exist_ok=True)
        log_file = target_dir / "backend.jsonl"
        file_handler = RotatingFileHandler(
            filename=log_file,
            maxBytes=limit_bytes,
            backupCount=backups,
            encoding="utf-8",
        )
        file_handler.setFormatter(formatter)
        logger.addHandler(file_handler)

    return logger

def shutdown_logging() -> None:
    logger = logging.getLogger("nexa_backend")
    for handler in list(logger.handlers):
        try:
            handler.flush()
            handler.close()
        finally:
            logger.removeHandler(handler)

def log_event(
    level: str,
    module: str,
    event: str,
    message: str,
    data: dict[str, Any] | None = None,
    exc_info: bool = False,
) -> None:
    root_logger = logging.getLogger("nexa_backend")
    if not root_logger.handlers:
        configure_logging(log_to_file=False)

    mod_logger = logging.getLogger(f"nexa_backend.{module}")
    log_method = getattr(mod_logger, level.lower(), mod_logger.info)
    log_method(message, extra={"event": event, "data": data}, exc_info=exc_info)
