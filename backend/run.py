import socket
import sys
import uvicorn
from app.api.v1.routes import register_uvicorn_server
from app.core.config import settings
from app.core.logger import configure_logging, log_event, shutdown_logging

def is_ipv4_port_available(host: str, port: int) -> bool:
    bind_ip = "127.0.0.1" if host == "localhost" else host
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sock:
        try:
            sock.bind((bind_ip, port))
            return True
        except OSError:
            return False

def main() -> None:
    configure_logging()
    if not is_ipv4_port_available(settings.host, settings.port):
        log_event(
            "CRITICAL",
            "runner",
            "port_conflict",
            f"A porta IPv4 {settings.port} em {settings.host} já está ocupada.",
            data={"host": settings.host, "port": settings.port},
        )
        shutdown_logging()
        sys.exit(1)

    try:
        config = uvicorn.Config(
            "app.main:app",
            host=settings.host,
            port=settings.port,
            workers=settings.workers,
            log_level=settings.log_level.lower(),
            access_log=False,
            proxy_headers=False,
            server_header=False,
        )
        server = uvicorn.Server(config)
        register_uvicorn_server(server)
        server.run()
    except Exception as exc:
        log_event(
            "CRITICAL",
            "runner",
            "startup_failure",
            f"Falha crítica ao iniciar o servidor Uvicorn: {type(exc).__name__}",
            exc_info=True,
        )
        shutdown_logging()
        sys.exit(1)

if __name__ == "__main__":
    main()
