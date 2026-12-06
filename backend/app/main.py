from contextlib import asynccontextmanager
from fastapi import FastAPI
from app.api.router import api_router
from app.core.config import settings
from app.core.exceptions import register_exception_handlers
from app.core.logger import log_event
from app.schemas.system import RootIdentityResponse, ServiceStatus
from app.services.hardware_monitor import hardware_monitor
from app.services.service_registry import service_registry


@asynccontextmanager
async def lifespan(app: FastAPI):
    settings.ensure_directories()
    hardware_monitor.reset_uptime()
    service_registry.set_status("backend", ServiceStatus.RUNNING, "Servidor FastAPI ativo")
    if settings.enable_hardware_monitoring:
        service_registry.set_status("hardware_monitoring", ServiceStatus.RUNNING, "Monitoramento psutil ativo")

    log_event(
        "INFO",
        "main",
        "startup",
        f"{settings.app_name} v{settings.app_version} inicializado em http://{settings.host}:{settings.port}",
        data={"environment": settings.environment, "host": settings.host, "port": settings.port},
    )

    yield

    log_event("INFO", "main", "shutdown", "Encerrando serviços do backend...")
    if settings.enable_hardware_monitoring:
        service_registry.set_status("hardware_monitoring", ServiceStatus.STOPPED, "Monitoramento encerrado")
    service_registry.set_status("backend", ServiceStatus.STOPPED, "Servidor encerrado de forma controlada")
    log_event("INFO", "main", "shutdown_complete", "Backend encerrado com sucesso.")


def create_app() -> FastAPI:
    app = FastAPI(
        title=settings.app_name,
        version=settings.app_version,
        description="Núcleo de processamento local do Nexa AI Player (Fase 03).",
        docs_url="/docs",
        redoc_url=None,
        openapi_url="/openapi.json",
        lifespan=lifespan,
    )

    # Segurança: Nenhum CORS irrestrito habilitado nesta fase (acesso estritamente local)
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

