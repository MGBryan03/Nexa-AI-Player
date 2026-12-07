from contextlib import asynccontextmanager
from fastapi import FastAPI, Request, status
from fastapi.responses import JSONResponse
from app.api.router import api_router
from app.core.config import settings
from app.core.exceptions import register_exception_handlers
from app.core.logger import configure_logging, log_event, shutdown_logging
from app.schemas.system import RootIdentityResponse, ServiceStatus
from app.services.hardware_monitor import hardware_monitor
from app.services.resources import resource_manager
from app.services.service_registry import service_registry

ALLOWED_LOCAL_CLIENTS = {"127.0.0.1", "localhost"}
ALLOWED_HOST_HEADERS = {"127.0.0.1", "localhost"}

@asynccontextmanager
async def lifespan(app: FastAPI):
    configure_logging()
    service_registry.reset()
    try:
        service_registry.set_status("backend", ServiceStatus.INITIALIZING, "Inicializando núcleo FastAPI")
        await hardware_monitor.start()
        await resource_manager.start()
        service_registry.set_status("backend", ServiceStatus.RUNNING, "Servidor local ASGI ativo")

        log_event(
            "INFO",
            "main",
            "startup",
            f"{settings.app_name} v{settings.app_version} inicializado em http://{settings.host}:{settings.port}",
            data={"environment": settings.environment, "host": settings.host, "port": settings.port},
        )
        yield
    except Exception as exc:
        service_registry.set_status("backend", ServiceStatus.ERROR, f"Falha no ciclo de vida: {type(exc).__name__}")
        log_event(
            "CRITICAL",
            "main",
            "lifespan_error",
            f"Erro durante execução do backend: {type(exc).__name__}",
            exc_info=True,
        )
        raise
    finally:
        log_event("INFO", "main", "shutdown", "Iniciando encerramento controlado dos serviços...")
        try:
            await resource_manager.stop()
            await hardware_monitor.stop()
        finally:
            svc = service_registry.get("backend")
            if svc and svc.status != ServiceStatus.ERROR:
                service_registry.set_status("backend", ServiceStatus.STOPPED, "Servidor encerrado de forma controlada")
            log_event("INFO", "main", "shutdown_complete", "Recursos liberados e backend encerrado.")
            shutdown_logging()

def create_app() -> FastAPI:
    app = FastAPI(
        title=settings.app_name,
        version=settings.app_version,
        description="Núcleo de processamento local do Nexa AI Player (Fase 04.1).",
        docs_url="/docs",
        redoc_url=None,
        openapi_url="/openapi.json",
        lifespan=lifespan,
    )

    @app.middleware("http")
    async def enforce_localhost_only(request: Request, call_next):
        client_host = request.client.host if request.client else ""
        raw_host_header = request.headers.get("host", "").split(":")[0].lower()

        if client_host not in ALLOWED_LOCAL_CLIENTS or (raw_host_header and raw_host_header not in ALLOWED_HOST_HEADERS):
            log_event(
                "WARNING",
                "security",
                "external_access_blocked",
                "Tentativa de acesso fora da interface local bloqueada.",
                data={"client_host": client_host},
            )
            return JSONResponse(
                status_code=status.HTTP_403_FORBIDDEN,
                content={
                    "status": "error",
                    "error": {
                        "code": "LOCAL_ACCESS_ONLY",
                        "message": "Acesso permitido apenas via interface local IPv4 (127.0.0.1 / localhost).",
                        "details": {},
                    },
                },
            )
        return await call_next(request)

    register_exception_handlers(app)
    app.include_router(api_router)

    @app.get("/", response_model=RootIdentityResponse, tags=["Identificação"], summary="Identificação do backend")
    async def get_root() -> RootIdentityResponse:
        return RootIdentityResponse(
            name=settings.app_name,
            version=settings.app_version,
            environment=settings.environment,
        )

    return app

app = create_app()
