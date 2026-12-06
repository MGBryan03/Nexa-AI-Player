from fastapi import APIRouter
from app.api.v1 import hardware, routes, ws_telemetry

api_router = APIRouter(prefix="/api/v1")
api_router.include_router(routes.router)
api_router.include_router(hardware.router)
api_router.include_router(ws_telemetry.ws_router)
