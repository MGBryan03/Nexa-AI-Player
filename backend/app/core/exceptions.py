from fastapi import FastAPI, Request, status
from fastapi.exceptions import RequestValidationError
from fastapi.responses import JSONResponse
from starlette.exceptions import HTTPException as StarletteHTTPException
from app.core.logger import log_event


class NexaBackendError(Exception):
    def __init__(
        self,
        code: str,
        message: str,
        status_code: int = status.HTTP_500_INTERNAL_SERVER_ERROR,
        details: dict | None = None,
    ):
        self.code = code
        self.message = message
        self.status_code = status_code
        self.details = details or {}
        super().__init__(message)


class ConfigurationError(NexaBackendError):
    def __init__(self, message: str, details: dict | None = None):
        super().__init__("CONFIGURATION_ERROR", message, status.HTTP_500_INTERNAL_SERVER_ERROR, details)


class ServiceUnavailableError(NexaBackendError):
    def __init__(self, service_name: str, message: str | None = None):
        msg = message or f"O serviço '{service_name}' está indisponível ou desabilitado."
        super().__init__("SERVICE_UNAVAILABLE", msg, status.HTTP_503_SERVICE_UNAVAILABLE, {"service": service_name})


class MetricsCollectionError(NexaBackendError):
    def __init__(self, message: str = "Falha ao coletar métricas reais do hardware."):
        super().__init__("METRICS_COLLECTION_ERROR", message, status.HTTP_503_SERVICE_UNAVAILABLE)


def _error_response(status_code: int, code: str, message: str, details: dict | None = None) -> JSONResponse:
    return JSONResponse(
        status_code=status_code,
        content={
            "status": "error",
            "error": {
                "code": code,
                "message": message,
                "details": details or {},
            },
        },
    )


def register_exception_handlers(app: FastAPI) -> None:
    @app.exception_handler(NexaBackendError)
    async def handle_nexa_error(request: Request, exc: NexaBackendError) -> JSONResponse:
        log_event(
            "ERROR",
            "exceptions",
            exc.code.lower(),
            exc.message,
            data={"route": request.url.path, "details": exc.details},
        )
        return _error_response(exc.status_code, exc.code, exc.message, exc.details)

    @app.exception_handler(RequestValidationError)
    async def handle_validation_error(request: Request, exc: RequestValidationError) -> JSONResponse:
        sanitized_errors = [
            {"loc": [str(part) for part in err.get("loc", [])], "msg": err.get("msg", "Valor inválido")}
            for err in exc.errors()
        ]
        log_event(
            "WARNING",
            "exceptions",
            "validation_error",
            "Dados de entrada inválidos na requisição.",
            data={"route": request.url.path},
        )
        return _error_response(
            status.HTTP_422_UNPROCESSABLE_ENTITY,
            "INVALID_INPUT",
            "Os dados enviados na requisição são inválidos.",
            {"errors": sanitized_errors},
        )

    @app.exception_handler(StarletteHTTPException)
    async def handle_http_error(request: Request, exc: StarletteHTTPException) -> JSONResponse:
        code = (
            "UNAUTHORIZED"
            if exc.status_code == 401
            else "NOT_FOUND"
            if exc.status_code == 404
            else "HTTP_ERROR"
        )
        message = (
            "Credenciais de sessão ausentes ou inválidas."
            if exc.status_code == 401
            else "O recurso solicitado não existe."
            if exc.status_code == 404
            else "Erro na requisição HTTP."
        )
        return _error_response(exc.status_code, code, message)

    @app.exception_handler(Exception)
    async def handle_unexpected_error(request: Request, exc: Exception) -> JSONResponse:
        log_event(
            "CRITICAL",
            "exceptions",
            "unhandled_exception",
            f"Erro interno inesperado: {type(exc).__name__}",
            data={"route": request.url.path},
            exc_info=True,
        )
        return _error_response(
            status.HTTP_500_INTERNAL_SERVER_ERROR,
            "INTERNAL_SERVER_ERROR",
            "Ocorreu um erro interno inesperado no servidor.",
        )
