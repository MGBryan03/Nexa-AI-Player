"""Communication contracts only. No running server or AI engine in Phase 01.1."""
from typing import Literal, Any
from pydantic import BaseModel, Field, ConfigDict

class Envelope(BaseModel):
    model_config = ConfigDict(extra="forbid")
    version: Literal[1]
    id: str = Field(min_length=1, max_length=100)
    timestamp: str
    type: Literal["health", "telemetry", "error", "agent_state"]
    payload: Any

class ServiceHealth(BaseModel):
    capture: Literal["unavailable"] = "unavailable"
    vision: Literal["unavailable"] = "unavailable"
    simulation: Literal["unavailable"] = "unavailable"
    training: Literal["unavailable"] = "unavailable"

class Resources(BaseModel):
    cpu_percent: float | None = Field(default=None, ge=0, le=100)
    gpu_percent: float | None = Field(default=None, ge=0, le=100)
    ram_mb: float | None = Field(default=None, ge=0)
    vram_mb: float | None = Field(default=None, ge=0)
