from pathlib import Path
from typing import Literal
from pydantic import Field, field_validator
from pydantic_settings import BaseSettings, SettingsConfigDict

BASE_DIR = Path(__file__).resolve().parents[2]
PROJECT_ROOT = BASE_DIR.parent


class Settings(BaseSettings):
    model_config = SettingsConfigDict(
        env_file=BASE_DIR / ".env",
        env_file_encoding="utf-8",
        extra="ignore",
    )

    # Identificação
    app_name: str = Field(default="Nexa AI Player Backend", min_length=1)
    app_version: str = Field(default="0.3.0", min_length=1)
    environment: Literal["development", "testing", "production"] = "development"

    # Rede e Servidor (Segurança: restrito ao loopback)
    host: str = Field(default="127.0.0.1")
    port: int = Field(default=8765, ge=1024, le=65535)
    workers: int = Field(default=1, ge=1, le=1)

    # Logs
    log_level: Literal["DEBUG", "INFO", "WARNING", "ERROR", "CRITICAL"] = "INFO"
    log_to_file: bool = True
    log_max_bytes: int = Field(default=5 * 1024 * 1024, ge=1024)  # 5 MB
    log_backup_count: int = Field(default=3, ge=1, le=10)

    # Monitoramento e Limites Operacionais
    monitoring_interval_seconds: float = Field(default=2.0, gt=0.1, le=60.0)
    max_cpu_percent_threshold: float = Field(default=85.0, gt=0.0, le=100.0)
    max_ram_percent_threshold: float = Field(default=85.0, gt=0.0, le=100.0)

    # Diretórios locais
    logs_dir: Path = Field(default=BASE_DIR / "logs")
    datasets_dir: Path = Field(default=PROJECT_ROOT / "datasets")
    models_dir: Path = Field(default=PROJECT_ROOT / "models")

    # Feature flags dos serviços
    enable_hardware_monitoring: bool = True
    enable_visual_capture: bool = False
    enable_computer_vision: bool = False
    enable_simulation: bool = False
    enable_training: bool = False
    enable_agents: bool = False
    enable_models_manager: bool = False
    enable_database: bool = False
    enable_telemetry: bool = False

    @field_validator("host")
    @classmethod
    def validate_local_host(cls, value: str) -> str:
        allowed_hosts = {"127.0.0.1", "localhost", "::1"}
        if value not in allowed_hosts:
            raise ValueError(
                f"Host '{value}' não permitido. Por segurança, o backend deve rodar apenas localmente ({allowed_hosts})."
            )
        return value

    def ensure_directories(self) -> None:
        if self.log_to_file:
            self.logs_dir.mkdir(parents=True, exist_ok=True)


settings = Settings()
