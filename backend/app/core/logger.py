import json
import logging
import sys
from datetime import datetime, timezone
from logging.handlers import RotatingFileHandler
from typing import Any
from app.core.config import settings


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
            log_payload["data"] = extra_data

        if record.exc_info:
            log_payload["exception"] = self.formatException(record.exc_info)

        return json.dumps(log_payload, ensure_ascii=False)


def setup_logging() -> logging.Logger:
    logger = logging.getLogger("nexa_backend")
    logger.setLevel(getattr(logging, settings.log_level))
    logger.propagate = False

    if logger.handlers:
        logger.handlers.clear()

    formatter = JsonFormatter()

    console_handler = logging.StreamHandler(sys.stdout)
    console_handler.setFormatter(formatter)
    logger.addHandler(console_handler)

    if settings.log_to_file:
        settings.ensure_directories()
        log_file = settings.logs_dir / "backend.jsonl"
        file_handler = RotatingFileHandler(
            filename=log_file,
            maxBytes=settings.log_max_bytes,
            backupCount=settings.log_backup_count,
            encoding="utf-8",
        )
        file_handler.setFormatter(formatter)
        logger.addHandler(file_handler)

    return logger


logger = setup_logging()


def log_event(
    level: str,
    module: str,
    event: str,
    message: str,
    data: dict[str, Any] | None = None,
    exc_info: bool = False,
) -> None:
    mod_logger = logging.getLogger(f"nexa_backend.{module}")
    log_method = getattr(mod_logger, level.lower(), mod_logger.info)
    log_method(message, extra={"event": event, "data": data}, exc_info=exc_info)
