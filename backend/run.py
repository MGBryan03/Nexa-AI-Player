import socket
import sys
import uvicorn
from app.core.config import settings
from app.core.logger import log_event


def is_port_in_use(host: str, port: int) -> bool:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sock:
        sock.settimeout(0.5)
        return sock.connect_ex((host, port)) == 0


def main() -> None:
    if is_port_in_use(settings.host, settings.port):
        log_event(
            "CRITICAL",
            "runner",
            "port_conflict",
            f"A porta {settings.port} em {settings.host} já está em uso por outro processo.",
            data={"host": settings.host, "port": settings.port},
        )
        sys.exit(1)

    try:
        uvicorn.run(
            "app.main:app",
            host=settings.host,
            port=settings.port,
            workers=settings.workers,
            log_level=settings.log_level.lower(),
            access_log=False,
        )
    except Exception as exc:
        log_event(
            "CRITICAL",
            "runner",
            "startup_failure",
            f"Falha crítica ao iniciar o servidor Uvicorn: {exc}",
            exc_info=True,
        )
        sys.exit(1)


if __name__ == "__main__":
    main()

