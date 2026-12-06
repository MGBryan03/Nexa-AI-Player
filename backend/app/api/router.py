from fastapi import APIRouter
from app.api.v1.routes import router as v1_router
from app.api.v1.ws_telemetry import ws_router

api_router = APIRouter(prefix="/api/v1")
api_router.include_router(v1_router)
api_router.include_router(ws_router)
